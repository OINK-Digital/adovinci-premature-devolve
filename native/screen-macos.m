// The system picker grants this stream access to the display the user selects.
// stdout carries tightly packed I420 frames to Studio's existing Source reader.
#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <unistd.h>

static void fail(NSError *error) {
    fprintf(stderr, "Screen sharing: %s\n", error.localizedDescription.UTF8String ?: "Could not start stream");
    exit(1);
}

@interface DisplayCapture : NSObject <SCContentSharingPickerObserver, SCStreamOutput, SCStreamDelegate>
@property(strong) SCStream *stream;
@property(strong) SCStreamConfiguration *config;
@property(strong) NSMutableData *frame;
@end

@implementation DisplayCapture
- (void)contentSharingPicker:(SCContentSharingPicker *)picker didCancelForStream:(SCStream *)stream {
    if (!stream) exit(2);
}
- (void)contentSharingPickerStartDidFailWithError:(NSError *)error { fail(error); }
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error { fail(error); }
- (void)contentSharingPicker:(SCContentSharingPicker *)picker didUpdateWithFilter:(SCContentFilter *)filter
                   forStream:(SCStream *)existing {
    if (existing || self.stream) return;
    self.stream = [[SCStream alloc] initWithFilter:filter configuration:self.config delegate:self];
    NSError *error = nil;
    if (![self.stream addStreamOutput:self type:SCStreamOutputTypeScreen
                   sampleHandlerQueue:dispatch_queue_create("studio.display", DISPATCH_QUEUE_SERIAL)
                                error:&error]) fail(error);
    [self.stream startCaptureWithCompletionHandler:^(NSError *e) { if (e) fail(e); }];
}
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(SCStreamOutputType)type {
    if (!CMSampleBufferIsValid(sample)) return;
    CVPixelBufferRef image = CMSampleBufferGetImageBuffer(sample);
    if (!image) return; // Idle notifications have no pixels. Studio keeps the last frame.
    size_t w = self.config.width, h = self.config.height;
    if (CVPixelBufferGetWidth(image) != w || CVPixelBufferGetHeight(image) != h ||
        CVPixelBufferGetPixelFormatType(image) != kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
        exit(3);
    if (CVPixelBufferLockBaseAddress(image, kCVPixelBufferLock_ReadOnly)) return;
    uint8_t *y = self.frame.mutableBytes, *u = y + w*h, *v = u + w*h/4;
    const uint8_t *luma = CVPixelBufferGetBaseAddressOfPlane(image, 0);
    const uint8_t *uv = CVPixelBufferGetBaseAddressOfPlane(image, 1);
    size_t sy = CVPixelBufferGetBytesPerRowOfPlane(image, 0);
    size_t suv = CVPixelBufferGetBytesPerRowOfPlane(image, 1);
    for (size_t row = 0; row < h; ++row) memcpy(y + row*w, luma + row*sy, w);
    for (size_t row = 0; row < h/2; ++row) {
        for (size_t x = 0; x < w; x += 2) {
            *u++ = uv[row*suv+x];
            *v++ = uv[row*suv+x+1];
        }
    }
    CVPixelBufferUnlockBaseAddress(image, kCVPixelBufferLock_ReadOnly);
    if (fwrite(y, 1, self.frame.length, stdout) != self.frame.length || fflush(stdout)) exit(1);
}
@end

int main(int argc, char **argv) {
    @autoreleasepool {
        // Resolve the camera prompt before FFmpeg starts its AVFoundation session.
        if (argc == 2 && strcmp(argv[1], "--camera-access") == 0) {
            AVAuthorizationStatus status = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
            if (status == AVAuthorizationStatusAuthorized) return 0;
            if (status == AVAuthorizationStatusRestricted) return 5;
            if (status == AVAuthorizationStatusDenied) return 4;
            [AVCaptureDevice requestAccessForMediaType:AVMediaTypeVideo completionHandler:^(BOOL allowed) {
                exit(allowed ? 0 : 4);
            }];
            dispatch_main();
        }
        if (argc != 3) return 1;
        int w = atoi(argv[1]), h = atoi(argv[2]);
        if (w < 2 || h < 2 || w > 4096 || h > 4096 || (w|h)&1) return 1;
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        DisplayCapture *capture = [DisplayCapture new];
        capture.frame = [NSMutableData dataWithLength:w*h*3/2];
        SCStreamConfiguration *cfg = [SCStreamConfiguration new];
        cfg.width = w;
        cfg.height = h;
        cfg.minimumFrameInterval = CMTimeMake(1, 30);
        cfg.showsCursor = YES;
        cfg.preservesAspectRatio = YES;
        cfg.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
        capture.config = cfg;
        SCContentSharingPicker *picker = SCContentSharingPicker.sharedPicker;
        SCContentSharingPickerConfiguration *policy = [SCContentSharingPickerConfiguration new];
        policy.allowedPickerModes = SCContentSharingPickerModeSingleDisplay;
        policy.allowsChangingSelectedContent = NO;
        picker.defaultConfiguration = policy;
        [picker addObserver:capture];
        picker.active = YES;
        pid_t parent = getppid();
        [NSTimer scheduledTimerWithTimeInterval:1 repeats:YES block:^(NSTimer *timer) {
            if (getppid() != parent) exit(0);
        }];
        dispatch_async(dispatch_get_main_queue(), ^{
            [NSApp activate];
            [picker presentPickerUsingContentStyle:SCShareableContentStyleDisplay];
        });
        [NSApp run];
        [picker removeObserver:capture];
    }
}
