// Narrow C ABI. A session belongs to one Rust worker. No FFmpeg struct crosses the ABI.
#include <cstdint>
#include <cstdio>
#include <cmath>
#include <cstring>
#include <memory>
#include <vector>
extern "C" {
#include <libavformat/avformat.h>
#include <libavcodec/avcodec.h>
#include <libavfilter/avfilter.h>
#include <libavfilter/buffersink.h>
#include <libavfilter/buffersrc.h>
#include <libavutil/imgutils.h>
#include <libavutil/display.h>
}
#ifdef _WIN32
#define API extern "C" __declspec(dllexport)
#else
#define API extern "C" __attribute__((visibility("default")))
#endif

namespace {
using Cancel = int (*)(void*);
struct Source { const char *path; double start, length; };
// Layers in a graph share a decode device. Destroy it on the worker, outside the loader lock.
struct Device {
    AVBufferRef *ref = nullptr;
    ~Device(){av_buffer_unref(&ref);}
};

struct Reader {
    AVFormatContext *file = nullptr;
    AVCodecContext *decoder = nullptr;
    bool transferred = false;
    AVPixelFormat hardware = AV_PIX_FMT_NONE;
    AVPacket *pkt = av_packet_alloc();
    AVFrame *decoded = av_frame_alloc(), *frame = av_frame_alloc();
    AVFilterContext *src = nullptr;
    AVStream *stream = nullptr;
    int64_t first = 0, end = 0;
    bool draining = false, closed = false, pending = false;
    ~Reader() {
        av_frame_free(&frame); av_frame_free(&decoded); av_packet_free(&pkt);
        avcodec_free_context(&decoder); avformat_close_input(&file);
    }
    static AVPixelFormat choose(AVCodecContext *ctx,const AVPixelFormat *formats) {
        auto &r=*static_cast<Reader*>(ctx->opaque);
        for(auto f=formats; *f!=AV_PIX_FMT_NONE; ++f) if(*f==r.hardware) return *f;
        return avcodec_default_get_format(ctx,formats);
    }
    bool open(const Source &in, bool hw, Cancel cancel, void *user, Device &shared) {
        file=avformat_alloc_context();
        if(!file || !pkt || !decoded || !frame) return false;
        file->interrupt_callback={cancel,user};
        AVDictionary *options=nullptr;
        av_dict_set(&options,"protocol_whitelist","file",0);
        int ret=avformat_open_input(&file,in.path,nullptr,&options);
        av_dict_free(&options);
        if(ret<0 || avformat_find_stream_info(file,nullptr)<0) return false;
        for(unsigned i=0;i<file->nb_streams;i++) {
            if(file->streams[i]->codecpar->codec_type==AVMEDIA_TYPE_VIDEO) {stream=file->streams[i];break;}
        }
        if(!stream || stream->disposition&AV_DISPOSITION_ATTACHED_PIC) return false;
        auto par=stream->codecpar;
        if(av_packet_side_data_get(par->coded_side_data,par->nb_coded_side_data,AV_PKT_DATA_DISPLAYMATRIX)) return false;
        auto codec=avcodec_find_decoder(par->codec_id);
        if(!codec || !(decoder=avcodec_alloc_context3(codec))) return false;
        if(avcodec_parameters_to_context(decoder,par)<0) return false;
        decoder->pkt_timebase=stream->time_base;
        decoder->thread_count=4;
        if(hw) {
#ifdef _WIN32
            auto type=AV_HWDEVICE_TYPE_D3D11VA;
#else
            auto type=AV_HWDEVICE_TYPE_VIDEOTOOLBOX;
#endif
            for(int i=0;;i++){
                auto cfg=avcodec_get_hw_config(codec,i);
                if(!cfg) break;
                if(cfg->device_type!=type || !(cfg->methods&AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX)) continue;
                if(!shared.ref && av_hwdevice_ctx_create(&shared.ref,type,nullptr,nullptr,0)<0) break;
                decoder->hw_device_ctx=av_buffer_ref(shared.ref);
                if(!decoder->hw_device_ctx) return false;
                hardware=cfg->pix_fmt;
                decoder->opaque=this;
                decoder->get_format=choose;
                decoder->thread_count=1;
                break;
            }
        }
        if(avcodec_open2(decoder,codec,nullptr)<0) return false;
        auto tb=stream->time_base;
        int64_t base=file->start_time==AV_NOPTS_VALUE?0:file->start_time;
        first=av_rescale_q(base+llround(in.start*AV_TIME_BASE),AV_TIME_BASE_Q,tb);
        end=first+av_rescale_q(llround(in.length*AV_TIME_BASE),AV_TIME_BASE_Q,tb);
        if(in.start>0 && av_seek_frame(file,stream->index,first,AVSEEK_FLAG_BACKWARD)<0) return false;
        return next()==1;
    }
    // Return one frame in presentation order, excluding keyframe preroll.
    int next(){
        for(;;){
            if(file->interrupt_callback.callback(file->interrupt_callback.opaque)) return -1;
            av_frame_unref(decoded);
            int rc=avcodec_receive_frame(decoder,decoded);
            if(rc==AVERROR_EOF) return 0;
            if(rc==AVERROR(EAGAIN)){
                if(draining) return -1;
                do {
                    av_packet_unref(pkt);
                    rc=av_read_frame(file,pkt);
                } while(rc>=0 && pkt->stream_index!=stream->index);
                if(rc<0 && rc!=AVERROR_EOF) return -1;
                draining=rc<0;
                if(avcodec_send_packet(decoder,draining?nullptr:pkt)<0) return -1;
                continue;
            }
            if(rc<0 || decoded->best_effort_timestamp==AV_NOPTS_VALUE) return -1;
            auto pts=decoded->best_effort_timestamp;
            if(pts<first) continue;
            if(pts>=end) return 0;
            av_frame_unref(frame);
            if(decoded->format==hardware){
                transferred=true;
                if(av_hwframe_transfer_data(frame,decoded,0)<0 || av_frame_copy_props(frame,decoded)<0) return -1;
            }else av_frame_move_ref(frame,decoded);
            frame->pts=pts-first;
            pending=true;
            return 1;
        }
    }
    bool connect(AVFilterGraph *graph,AVFilterInOut *link){
        src=avfilter_graph_alloc_filter(graph,avfilter_get_by_name("buffer"),link->name);
        if(!src) return false;
        auto params=av_buffersrc_parameters_alloc();
        if(!params) return false;
        params->width=frame->width; params->height=frame->height;
        params->format=frame->format; params->time_base=stream->time_base;
        params->frame_rate=av_guess_frame_rate(file,stream,frame);
        params->sample_aspect_ratio=frame->sample_aspect_ratio;
        params->color_space=frame->colorspace; params->color_range=frame->color_range;
        int rc=av_buffersrc_parameters_set(src,params);
        av_free(params);
        return rc>=0 && avfilter_init_str(src,nullptr)>=0 &&
               avfilter_link(src,0,link->filter_ctx,link->pad_idx)>=0;
    }
    bool feed(){
        if(!pending){
            auto rc=next();
            if(rc<0) return false;
            if(!rc){
                closed=true;
                return av_buffersrc_close(src,end-first,0)>=0;
            }
        }
        pending=false;
        return av_buffersrc_add_frame_flags(src,frame,0)>=0;
    }
};
struct Session {
    Device shared;
    AVFilterGraph *graph=avfilter_graph_alloc();
    AVFilterContext *sink=nullptr;
    AVFilterInOut *inputs=nullptr,*outputs=nullptr;
    AVFrame *out=av_frame_alloc();
    std::vector<std::unique_ptr<Reader>> readers;
    ~Session(){
        avfilter_inout_free(&inputs);avfilter_inout_free(&outputs);
        av_frame_free(&out);avfilter_graph_free(&graph);
    }
};
}

API void *ado_open_v1(const Source *sources,int count,const char *graph,int hw,Cancel cancel,void *user) noexcept {
    try{
        auto s=std::make_unique<Session>();
        if(!s->graph || !s->out || count<1 || count>8) return nullptr;
        s->graph->nb_threads=4;
        if(avfilter_graph_parse2(s->graph,graph,&s->inputs,&s->outputs)<0) return nullptr;
        if(!s->outputs || s->outputs->next) return nullptr;
        s->readers.resize(count);
        for(auto link=s->inputs; link; link=link->next){
            int i=-1;
            if(!link->name || sscanf(link->name,"%d:",&i)!=1 || i<0 || i>=count || s->readers[i]) return nullptr;
            auto r=std::make_unique<Reader>();
            if(!r->open(sources[i],hw!=0,cancel,user,s->shared) || !r->connect(s->graph,link)) return nullptr;
            s->readers[i]=std::move(r);
        }
        for(auto &r:s->readers) if(!r) return nullptr;
        if(avfilter_graph_create_filter(&s->sink,avfilter_get_by_name("buffersink"),"output",nullptr,nullptr,s->graph)<0 ||
           avfilter_link(s->outputs->filter_ctx,s->outputs->pad_idx,s->sink,0)<0 ||
           avfilter_graph_config(s->graph,nullptr)<0) return nullptr;
        return s.release();
    }catch(...){return nullptr;}
}
API int ado_frame_v1(void *session,uint8_t *dst,int bytes,int width,int height) noexcept {
    auto &s=*static_cast<Session*>(session);
    av_frame_unref(s.out);
    for(;;){
        int rc=av_buffersink_get_frame(s.sink,s.out);
        if(rc==AVERROR_EOF) return 0;
        if(rc==AVERROR(EAGAIN)){
            bool fed=false;
            for(auto &r:s.readers) if(!r->closed && av_buffersrc_get_nb_failed_requests(r->src)){
                if(!r->feed())return -1;
                fed=true;
            }
            if(!fed)return -1;
            continue;
        }
        if(rc<0 || s.out->width!=width || s.out->height!=height) return -1;
        return av_image_copy_to_buffer(dst,bytes,s.out->data,s.out->linesize,
                    static_cast<AVPixelFormat>(s.out->format),width,height,1);
    }
}
API void ado_close_v1(void *session) noexcept { delete static_cast<Session*>(session); }


API int ado_hardware_v1(void *session,int index) noexcept {
    auto &s=*static_cast<Session*>(session);
    return index>=0 && static_cast<size_t>(index)<s.readers.size() && s.readers[index]->transferred;
}
