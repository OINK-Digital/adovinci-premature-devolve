"""Embedded capture worker. Only binary packets go to stdout."""
import ctypes
import json
import os
from pathlib import Path
import queue
import re
import struct
import subprocess as sp
import sys
import threading
import time

WIN = sys.platform == "win32"
SCREEN_HELPER = os.environ.get("ADOVINCI_SCREEN_HELPER") if sys.platform == "darwin" else None
if SCREEN_HELPER:
    import platform
    if int(platform.mac_ver()[0].split(".")[0]) < 14:
        SCREEN_HELPER = None
FF = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-nostdin", "-n"]
OPTIONS = {"creationflags": sp.CREATE_NO_WINDOW} if WIN else {}
BASE = Path.home() / ".adovinci"
MODEL = BASE / "models" / "rvm_mobilenetv3_fp32.onnx"
if sys.platform == "darwin" and os.environ.get("ADOVINCI_BUNDLED_MODELS"):
    bundled = Path(os.environ["ADOVINCI_BUNDLED_MODELS"]) / MODEL.name
    if bundled.is_file():
        MODEL = bundled
if WIN and (BASE / "studio-dml").is_dir():
    sys.path.insert(0, str(BASE / "studio-dml"))
output_lock = threading.Lock()


def devices():
    cameras, screens = [], []
    backend = "dshow" if WIN else "avfoundation"
    cmd = ["ffmpeg", "-hide_banner", "-list_devices", "true", "-f", backend,
           "-i", "dummy" if WIN else ""]
    log = sp.run(cmd, capture_output=True, timeout=12, **OPTIONS).stderr.decode(errors="replace")
    if WIN:
        for name in re.findall(r'"(.*?)" \(video\)', log):
            number = sum(c[0].split("  ·  ")[0] == name for c in cameras)
            cameras.append([name + (f"  ·  {number+1}" if number else ""),
                            ["-f", "dshow", "-video_device_number", str(number), "-i", "video=" + name]])
        user = ctypes.windll.user32
        user.SetProcessDPIAware()

        @ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_ssize_t)
        def visit(hwnd, _):
            buf = ctypes.create_unicode_buffer(512)
            h = ctypes.c_void_p(hwnd)
            if user.IsWindowVisible(h) and user.GetWindowTextW(h, buf, len(buf)):
                if not user.IsIconic(h):
                    screens.append([buf.value, ["-f", "gdigrab", "-framerate", "30",
                                                "-i", f"hwnd={hwnd}"]])
            return 1
        user.EnumWindows(visit, 0)
    elif sys.platform == "darwin":
        for idx, name in re.findall(r"\[(\d+)\] (.+)", log.split("AVFoundation audio")[0]):
            target = screens if "Capture screen" in name else cameras
            args = ["-f", "avfoundation", "-framerate", "30"]
            if target is cameras:
                # Use the first supported FaceTime format from the original working capture.
                args += ["-pixel_format", "uyvy422", "-probesize", "32", "-analyzeduration", "1"]
            else:
                args += ["-pixel_format", "nv12", "-capture_cursor", "1"]
            target.append([name, args + ["-i", idx + ":none"]])
        if SCREEN_HELPER:
            screens = [["Choose display on preview", ["mac-picker"]]]
    else:
        raise RuntimeError("Capture requires Windows or macOS")
    print(json.dumps(dict(cameras=cameras, screens=screens, model=MODEL.is_file())))


def packet(tag, data=b""):
    out = sys.stdout.buffer
    with output_lock:
        out.write(struct.pack("<cI", tag, len(data)))
        out.write(data)
        out.flush()


def load_model():
    import onnxruntime as ort
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = 3
    opts.enable_mem_pattern = False
    opts.log_severity_level = 3
    providers = [p for p in ("DmlExecutionProvider", "CUDAExecutionProvider", "CPUExecutionProvider")
                 if p in ort.get_available_providers()]
    session = ort.InferenceSession(str(MODEL), opts, providers=providers)
    recurrent = [np.zeros((1, 1, 1, 1), dtype=np.float32) for _ in range(4)]
    previous = None
    last_ratio = 0

    def predict(bgr, width, smoothing=0.):
        nonlocal recurrent, previous, last_ratio
        h, w = bgr.shape[:2]
        ratio = min(1., width / w)
        if last_ratio and ratio != last_ratio:
            recurrent = [np.zeros((1, 1, 1, 1), dtype=np.float32) for _ in range(4)]
            previous = None
        last_ratio = ratio
        rgb = cv2.cvtColor(bgr, cv2.COLOR_BGR2RGB)
        feed = {f"r{i+1}i": r for i, r in enumerate(recurrent)}
        feed["src"] = cv2.dnn.blobFromImage(rgb, 1/255.)
        feed["downsample_ratio"] = np.array([ratio], np.float32)
        _, alpha, *recurrent = session.run(None, feed)
        mask = cv2.convertScaleAbs(alpha[0, 0], alpha=255)
        if previous is not None and smoothing:
            mask = cv2.addWeighted(mask, 1-smoothing, previous, smoothing, 0)
        previous = mask
        return mask
    return predict


def make_mask(source, dest):
    cancel = threading.Event()

    def listen():
        os.read(sys.stdin.fileno(), 128)
        cancel.set()

    threading.Thread(target=listen, daemon=True).start()
    predict = load_model()
    video = cv2.VideoCapture(source, cv2.CAP_FFMPEG)
    if not video.isOpened():
        raise RuntimeError("Cannot open webcam recording")
    fps = video.get(cv2.CAP_PROP_FPS)
    total = video.get(cv2.CAP_PROP_FRAME_COUNT)
    w, h = (int(video.get(p)) for p in (cv2.CAP_PROP_FRAME_WIDTH, cv2.CAP_PROP_FRAME_HEIGHT))
    partial = dest + ".partial.mkv"
    cmd = FF + ["-f", "rawvideo", "-pix_fmt", "gray", "-s", f"{w}x{h}", "-r", str(fps),
                "-i", "-", "-c:v", "libx264", "-preset", "veryfast", "-crf", "13",
                "-threads", "2", "-g", "30", partial]
    count = 0
    with sp.Popen(cmd, stdin=sp.PIPE, **OPTIONS) as enc:
        while not cancel.is_set():
            ok, bgr = video.read()
            if not ok:
                break
            enc.stdin.write(predict(bgr, 512).tobytes())
            count += 1
            if count % 10 == 0:
                packet(b"P", str(int(count * 100 / max(total, count))).encode())
    video.release()
    if cancel.is_set():
        Path(partial).unlink(missing_ok=True)
        packet(b"D")
        return
    if enc.returncode or not count or count + 2 < total:
        raise RuntimeError("Incomplete webcam mask")
    os.replace(partial, dest)
    packet(b"D")


class Source:
    def __init__(self, args, size, tag):
        self.size, self.tag = size, tag
        self.frame = None
        self.updated = time.monotonic()
        w, h = size
        vf = (f"scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2,"
              f"pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1")
        self.picker = tag == b"S" and args == ["mac-picker"] and bool(SCREEN_HELPER)
        if self.picker:
            cmd = [SCREEN_HELPER, str(w), str(h)]
        else:
            cmd = FF + args + ["-an", "-vf", vf, "-pix_fmt", "yuv420p",
                               "-fps_mode", "passthrough", "-f", "rawvideo", "-"]
        self.proc = sp.Popen(cmd, stdout=sp.PIPE, **OPTIONS)
        self.reader = threading.Thread(target=self.read, daemon=True)
        self.reader.start()

    def read(self):
        n = self.size[0] * self.size[1] * 3 // 2
        while True:
            data = self.proc.stdout.read(n)
            if len(data) != n:
                return
            self.frame = data
            self.updated = time.monotonic()

    def bgr(self, frame):
        w, h = self.size
        return cv2.cvtColor(np.frombuffer(frame, np.uint8).reshape(h*3//2, w),
                            cv2.COLOR_YUV2BGR_I420)


def hotkeys(stop):
    from ctypes import wintypes
    user = ctypes.windll.user32
    keys = [i for i in (9, 10, 11) if user.RegisterHotKey(None, i, 0x4000, 0x6F+i)]
    packet(b"H", bytes(keys))
    try:
        msg = wintypes.MSG()
        while not stop.wait(.03):
            while user.PeekMessageW(ctypes.byref(msg), None, 0x312, 0x312, 1):
                packet(b"K", bytes([msg.wParam]))
    finally:
        for key in keys:
            user.UnregisterHotKey(None, key)


def capture(config):
    sources = []
    commands = queue.Queue()
    errors = queue.Queue()
    stop = threading.Event()
    workers = []
    outputs = []
    state = {"pair": None, "preview": True}

    def control():
        pending = b""
        while block := os.read(sys.stdin.fileno(), 4096):
            pending += block
            while b"\n" in pending:
                line, pending = pending.split(b"\n", 1)
                commands.put(json.loads(line))
        commands.put({"quit": True})

    def camera_access():
        # Permission dialogs run outside the first-frame timeout. Disconnect still works.
        check = sp.Popen([SCREEN_HELPER, "--camera-access"], stdin=sp.DEVNULL)
        try:
            while check.poll() is None:
                try:
                    msg = commands.get(timeout=.1)
                except queue.Empty:
                    continue
                if msg.get("quit"):
                    return False
                if "preview" in msg:
                    state["preview"] = msg["preview"]
                if "matte" in msg:
                    config.update(msg)
            if check.returncode == 4:
                raise RuntimeError("Webcam access denied. Enable AdoVinci in System Settings → Privacy & Security → Camera.")
            if check.returncode == 5:
                raise RuntimeError("Webcam use is restricted by macOS.")
            if check.returncode:
                raise RuntimeError(f"Webcam permission check failed (exit {check.returncode}).")
            return True
        finally:
            if check.poll() is None:
                check.kill()
            check.wait()

    def segment(cam):
        predict = None
        last = None
        while not stop.is_set():
            frame = cam.frame
            if not config["matte"] or frame is None or frame is last:
                stop.wait(.003)
                continue
            if predict is None:
                predict = load_model()
            last = frame
            alpha = predict(cam.bgr(frame), config.get("quality", 384), config.get("smooth", 0.))
            state["pair"] = frame, alpha

    def preview():
        while not stop.is_set():
            tick = time.monotonic()
            if state["preview"]:
                for src in sources:
                    frame = src.frame
                    mask = None
                    if src.tag == b"C" and config["matte"]:
                        pair = state["pair"]
                        if pair is None:
                            continue
                        frame, mask = pair
                    if frame is None:
                        continue
                    w, h = src.size
                    factor = min(1, (640 if src.tag == b"C" else 960) / w, 720 / h)
                    rgb = cv2.resize(src.bgr(frame), None, fx=factor, fy=factor)
                    if mask is not None:
                        alpha = cv2.resize(mask, (rgb.shape[1],rgb.shape[0]))
                        data = cv2.imencode(".png", np.dstack((rgb, alpha)),
                                            [cv2.IMWRITE_PNG_COMPRESSION, 1])[1]
                        packet(b"M", data)
                    else:
                        packet(src.tag, cv2.imencode(".jpg", rgb, [cv2.IMWRITE_JPEG_QUALITY,86])[1])
            stop.wait(max(0, tick + 1/15 - time.monotonic()))

    def guarded(fn, *args):
        try:
            fn(*args)
        except Exception as exc:
            errors.put(str(exc))

    def launch(fn, *args):
        thread = threading.Thread(target=guarded, args=(fn, *args), daemon=True)
        workers.append(thread)
        thread.start()

    def encode(name, size, frames):
        w, h = size
        gray = name == "Mask"
        cmd = FF + ["-f", "rawvideo", "-pix_fmt", "gray" if gray else "yuv420p",
                    "-s", f"{w}x{h}", "-r", "30", "-i", "-", "-c:v", "libx264",
                    "-preset", "veryfast" if gray else "ultrafast", "-crf", "13" if gray else "17",
                    "-threads", "2" if gray else "4", "-g", "30", "-cluster_time_limit",
                    "1000", str(folder / (name + ".mkv"))]
        with sp.Popen(cmd, stdin=sp.PIPE, **OPTIONS) as enc:
            while True:
                try:
                    data = frames.get(timeout=.1)
                except queue.Empty:
                    if stop.is_set():
                        break
                    continue
                enc.stdin.write(data)
        if enc.returncode:
            raise RuntimeError("Could not finish " + name)

    def start_output(name, size):
        frames = queue.Queue(maxsize=12)
        outputs.append((name, frames))
        launch(encode, name, size, frames)

    def write_until(now):
        nonlocal index
        if start is None or paused is not None:
            return
        # Sample all streams on one clock. Never attach a late mask to a newer camera frame.
        while start + index/30 < now:
            batch = {"Screen" if s.tag == b"S" else "Webcam": s.frame for s in sources}
            if masked:
                frame, alpha = state["pair"]
                batch.update(Webcam=frame, Mask=memoryview(alpha).cast("B"))
            for name, frames in outputs:
                try:
                    frames.put_nowait(batch[name])
                except queue.Full:
                    raise RuntimeError(name + " encoder fell behind. Try 720p.")
            index += 1

    start = paused = None
    index = 0
    threading.Thread(target=control, daemon=True).start()
    if config["camera"] and SCREEN_HELPER and not camera_access():
        packet(b"D")
        return
    pending_picker = config["screen"] == ["mac-picker"] and bool(config["camera"])
    try:
        if config["screen"] and not pending_picker:
            sources.append(Source(config["screen"], config["size"], b"S"))
        if config["camera"]:
            sources.append(Source(config["camera"], (1280, 720), b"C"))
            launch(segment, sources[-1])
        if WIN and config.get("hotkeys"):
            launch(hotkeys, stop)
        launch(preview)
        while True:
            if not errors.empty():
                raise RuntimeError(errors.get())
            if pending_picker and sources[0].frame is not None:
                sources.append(Source(config["screen"], config["size"], b"S"))
                pending_picker = False
            for src in sources:
                status = src.proc.poll()
                if src.picker:
                    # Picking a display can take time. A static display may emit no new frames.
                    if status is None:
                        continue
                    if start is None and config["camera"]:
                        # Keep the live camera. Do not record a partial take or a frozen screen.
                        sources.remove(src)
                        src.reader.join()
                        src.proc.stdout.close()
                        reason = "Screen selection cancelled" if status == 2 else "Screen sharing ended"
                        packet(b"W", (reason + ". Webcam preview is still live. Disconnect to choose sources again.").encode())
                        break
                    if status == 2:
                        raise RuntimeError("Screen selection cancelled. Start preview to choose a display.")
                    if status == 3:
                        raise RuntimeError("Screen sharing returned an unexpected frame format.")
                    raise RuntimeError("Screen sharing ended. Start preview to share again.")
                timeout = 30 if src.tag == b"C" and src.frame is None and sys.platform == "darwin" else 10
                if status is not None or time.monotonic() - src.updated > timeout:
                    name = "Screen" if src.tag == b"S" else "Webcam"
                    reason = ("did not start" if src.frame is None else "stopped delivering frames")
                    hint = ""
                    if sys.platform == "darwin":
                        detail = f"exit {status}" if status is not None else f"no frames for {timeout}s"
                        hint = f" ({detail})."
                        if src.tag == b"C":
                            hint += " Close any other camera app and retry preview."
                    raise RuntimeError(f"{name} {reason}{hint}")
            try:
                msg = commands.get(timeout=.008 if start is not None else .08)
            except queue.Empty:
                msg = {}
            now = time.monotonic()
            write_until(now)
            if msg.get("quit"):
                break
            if "preview" in msg:
                state["preview"] = msg["preview"]
            if "matte" in msg and start is None:
                if not msg["matte"]:
                    state["pair"] = None
                config.update(msg)
            if "pause" in msg and start is not None:
                if msg["pause"] and paused is None:
                    paused = now
                elif not msg["pause"] and paused is not None:
                    start += now-paused
                    paused = None
            if "record" in msg and start is None:
                if config["screen"] and not any(src.tag == b"S" for src in sources):
                    raise RuntimeError("Screen sharing ended before recording started.")
                folder = Path(msg["record"])
                masked = config["camera"] and config["matte"]
                if masked and state["pair"] is None:
                    raise RuntimeError("Wait for the webcam mask before recording")
                start = now
                for src in sources:
                    start_output("Screen" if src.tag == b"S" else "Webcam", src.size)
                if masked:
                    start_output("Mask", (1280,720))
    finally:
        stop.set()
        for src in sources:
            if src.proc.poll() is None:
                src.proc.kill()
            src.proc.wait()
            src.reader.join()
        for worker in workers:
            worker.join()
    if not errors.empty():
        raise RuntimeError(errors.get())
    packet(b"D")


if sys.argv[1] == "list":
    devices()
else:
    import cv2
    import numpy as np
    cv2.setNumThreads(2)
    if sys.argv[1] == "mask":
        make_mask(*sys.argv[2:])
    else:
        initial = bytearray()
        while chunk := os.read(sys.stdin.fileno(), 1):
            if chunk == b"\n":
                break
            initial += chunk
        capture(json.loads(initial))
