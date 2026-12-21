//! Embedded libmpv. All context and FBO operations stay on eframe's GL thread.
use crate::player::Player;
use adovinci::{model::Project, store::Store};
use anyhow::{Context as _, Result, ensure};
use eframe::{
    egui,
    glow::{self, HasContext},
};
use libloading::Library;
use std::{
    ffi::{CStr, CString, c_char, c_void},
    ptr::{null, null_mut},
    sync::Arc,
    time::{Duration, Instant},
};

type Handle = *mut c_void;
#[repr(C)]
struct Param(i32, Handle);
#[repr(C)]
struct GlInit(
    extern "C" fn(Handle, *const c_char) -> *const c_void,
    Handle,
);
#[repr(C)]
struct Event {
    id: i32,
    error: i32,
    tag: u64,
    data: Handle,
}
#[repr(C)]
struct Property {
    name: *const c_char,
    format: i32,
    data: Handle,
}
type Resolver<'a> = &'a dyn Fn(&CStr) -> *const c_void;
extern "C" fn resolve(ctx: Handle, name: *const c_char) -> *const c_void {
    // The GL loader is called synchronously by mpv_render_context_create.
    unsafe { (*ctx.cast::<Resolver>())(CStr::from_ptr(name)) }
}

macro_rules! api {
    ($($name:ident($($t:ty),*) -> $r:ty;)+) => {
        struct Api { $($name:unsafe extern "C" fn($($t),*)->$r,)+ _lib:Library }
        impl Api {
            fn load()->Result<Self>{
                let root=std::env::current_exe()?.parent().context("Application directory")?.to_owned();
                let paths=if cfg!(windows) {vec![root.join("native/libmpv-2.dll")]}
                    else if cfg!(target_os="macos") {vec![root.join("../Frameworks/libmpv.2.dylib"),"/opt/homebrew/lib/libmpv.2.dylib".into(),"/usr/local/lib/libmpv.2.dylib".into()]}
                    else {vec!["libmpv.so.2".into()]};
                unsafe {
                    let lib=paths.iter().find_map(|p|Library::new(p).ok()).context("libmpv 2 unavailable")?;
                    Ok(Self{$($name:*lib.get(concat!("mpv_",stringify!($name),"\0").as_bytes())?,)+_lib:lib})
                }
            }
        }
    };
}
api! {
    create()->Handle;
    set_option_string(Handle,*const c_char,*const c_char)->i32;
    initialize(Handle)->i32;
    render_context_create(*mut Handle,Handle,*mut Param)->i32;
    render_context_set_update_callback(Handle, Option<extern "C" fn(Handle)>,Handle)->();
    render_context_update(Handle)->u64;
    render_context_render(Handle,*mut Param)->i32;
    render_context_free(Handle)->();
    observe_property(Handle,u64,*const c_char,i32)->i32;
    wait_event(Handle,f64)->*const Event;
    command_async(Handle,u64,*const *const c_char)->i32;
    terminate_destroy(Handle)->();
}
extern "C" fn wake(ptr: Handle) {
    unsafe {
        (&*ptr.cast::<egui::Context>()).request_repaint();
    }
}
pub struct Native {
    wake_ctx: Box<egui::Context>,
    api: Api,
    handle: Handle,
    renderer: Handle,
    gl: Arc<glow::Context>,
    texture_format: i32,
    texture: Option<(glow::Texture, egui::TextureId)>,
    fbo: Option<glow::Framebuffer>,
    size: [u32; 2],
    active: bool,
    started: Instant,
    loaded: bool,
    ready: bool,
    decoder: String,
    generation: u64,
    acknowledged: bool,
    got_picture: bool,
    drag: Option<(i64, Instant, bool)>,
}

impl Native {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Result<Self> {
        ensure!(
            std::env::var_os("ADOVINCI_CPU_PREVIEW").is_none(),
            "CPU preview override"
        );
        let mut proc = cc.get_proc_address.context("OpenGL loader unavailable")?;
        let gl = cc.gl.clone().context("OpenGL unavailable")?;
        // Match egui_glow 0.31's managed textures. Its sRGB shader converts
        // linear samples back to display values. Sampling mpv's display-encoded
        // output from plain RGBA8 would apply that transfer a second time.
        use eframe::egui_glow::ShaderVersion;
        let srgb = ShaderVersion::get(&gl) == ShaderVersion::Es300
            || gl
                .supported_extensions()
                .iter()
                .any(|ext| ext.contains("sRGB"));
        let texture_format = if srgb {
            glow::SRGB8_ALPHA8
        } else {
            glow::RGBA8
        } as i32;
        let api = Api::load()?;
        unsafe {
            let handle = (api.create)();
            ensure!(!handle.is_null(), "libmpv creation failed");
            let mut n = Self {
                wake_ctx: Box::new(cc.egui_ctx.clone()),
                api,
                handle,
                renderer: null_mut(),
                gl,
                texture_format,
                texture: None,
                fbo: None,
                size: [0; 2],
                active: false,
                started: Instant::now(),
                loaded: false,
                ready: false,
                decoder: String::new(),
                generation: 0,
                acknowledged: false,
                got_picture: false,
                drag: None,
            };
            for (key, value) in [
                ("config", "no"),
                ("load-scripts", "no"),
                ("ytdl", "no"),
                ("vo", "libmpv"),
                ("hwdec", "auto"),
                ("audio-display", "no"),
                ("sub-auto", "no"),
                ("audio-file-auto", "no"),
                ("sid", "no"),
                ("osd-level", "0"),
                ("input-default-bindings", "no"),
                ("access-references", "no"),
                ("idle", "yes"),
                ("keep-open", "no"),
                ("demuxer-max-bytes", "64MiB"),
                ("demuxer-readahead-secs", "2"),
            ] {
                ensure!(
                    (n.api.set_option_string)(
                        handle,
                        CString::new(key)?.as_ptr(),
                        CString::new(value)?.as_ptr()
                    ) >= 0,
                    "mpv option {key}"
                );
            }
            ensure!((n.api.initialize)(handle) >= 0, "mpv initialization failed");
            let mut init = GlInit(resolve, (&mut proc as *mut Resolver).cast());
            let mut params = [
                Param(1, c"opengl".as_ptr().cast_mut().cast()),
                Param(2, (&mut init as *mut GlInit).cast()),
                Param(0, null_mut()),
            ];
            ensure!(
                (n.api.render_context_create)(&mut n.renderer, handle, params.as_mut_ptr()) >= 0,
                "mpv OpenGL setup failed"
            );
            (n.api.render_context_set_update_callback)(
                n.renderer,
                Some(wake),
                (&mut *n.wake_ctx as *mut egui::Context).cast(),
            );
            for (tag, key, format) in [(1, c"time-pos", 5), (2, c"hwdec-current", 1)] {
                ensure!(
                    (n.api.observe_property)(handle, tag, key.as_ptr(), format) >= 0,
                    "mpv property unavailable"
                );
            }
            Ok(n)
        }
    }

    fn command(&self, tag: u64, args: &[&str]) -> Result<()> {
        let strings = args
            .iter()
            .map(|s| CString::new(*s))
            .collect::<Result<Vec<_>, _>>()?;
        let mut ptrs: Vec<_> = strings.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(null());
        ensure!(
            unsafe { (self.api.command_async)(self.handle, tag, ptrs.as_ptr()) } >= 0,
            "mpv command rejected"
        );
        Ok(())
    }
    pub fn active(&self) -> bool {
        self.active
    }
    pub fn stop(&mut self) {
        self.drag = None;
        if self.active {
            let _ = self.command(0, &["stop"]);
            self.active = false;
        }
    }
    fn resize(&mut self, frame: &mut eframe::Frame, size: [u32; 2]) -> Result<()> {
        if self.size == size {
            return Ok(());
        }
        let gl = &self.gl;
        unsafe {
            let max = gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE) as u32;
            ensure!(size.iter().all(|s| *s <= max), "Display texture too large");
            if self.texture.is_none() {
                let fbo = gl.create_framebuffer().map_err(anyhow::Error::msg)?;
                self.fbo = Some(fbo);
                let tex = gl.create_texture().map_err(anyhow::Error::msg)?;
                // eframe owns the texture. Reallocate the same texture on resolution changes.
                self.texture = Some((tex, frame.register_native_glow_texture(tex)));
            }
            let tex = self.texture.unwrap().0;
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            for p in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, p, glow::LINEAR as i32);
            }
            for p in [glow::TEXTURE_WRAP_S, glow::TEXTURE_WRAP_T] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, p, glow::CLAMP_TO_EDGE as i32);
            }
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                self.texture_format,
                size[0] as i32,
                size[1] as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, self.fbo);
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(tex),
                0,
            );
            let complete =
                gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            ensure!(complete, "mpv framebuffer unavailable");
        }
        self.size = size;
        Ok(())
    }
    fn paint(&mut self) -> Result<()> {
        let gl = &self.gl;
        unsafe {
            let mut fbo = [
                self.fbo.unwrap().0.get() as i32,
                self.size[0] as i32,
                self.size[1] as i32,
                self.texture_format,
            ];
            // egui's top UV is zero. mpv's default offscreen orientation matches it.
            let mut block = 0i32;
            let mut params = [
                Param(3, fbo.as_mut_ptr().cast()),
                Param(12, (&mut block as *mut i32).cast()),
                Param(0, null_mut()),
            ];
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            // mpv already emits display values. Only decode sRGB on sampling.
            gl.disable(glow::FRAMEBUFFER_SRGB);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            let result = (self.api.render_context_render)(self.renderer, params.as_mut_ptr());
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.active_texture(glow::TEXTURE0);
            ensure!(result >= 0, "mpv render failed");
        }
        Ok(())
    }

    fn events(&mut self, player: &mut Player, fps: f64, end: i64) -> Result<bool> {
        for _ in 0..128 {
            // mpv event memory is borrowed until the next wait_event.
            let event = unsafe { &*(self.api.wait_event)(self.handle, 0.) };
            match event.id {
                0 => break,
                5 if event.tag == self.generation => {
                    ensure!(event.error >= 0, "mpv load failed ({})", event.error);
                    self.acknowledged = true;
                }
                6 => {
                    self.loaded = false;
                    self.ready = false;
                    self.got_picture = false;
                }
                8 => self.loaded = true,
                21 if self.loaded => self.ready = true,
                7 if self.acknowledged && !event.data.is_null() => {
                    let reason = unsafe { *event.data.cast::<i32>() };
                    if reason == 0 {
                        return Ok(true);
                    }
                    ensure!(reason != 4, "mpv could not decode this file");
                }
                22 if self.loaded && !event.data.is_null() => {
                    let prop = unsafe { &*event.data.cast::<Property>() };
                    if prop.data.is_null() {
                        continue;
                    }
                    match (event.tag, prop.format) {
                        (1, 5) if self.ready && !player.direct_scrub() => {
                            let time = unsafe { *prop.data.cast::<f64>() };
                            player.frame = ((time * fps).floor() as i64).clamp(0, end - 1);
                        }
                        (2, 1) => {
                            let ptr = unsafe { *prop.data.cast::<*const c_char>() };
                            if !ptr.is_null() {
                                self.decoder = unsafe { CStr::from_ptr(ptr) }
                                    .to_string_lossy()
                                    .into_owned();
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        Ok(false)
    }

    pub fn drive(
        &mut self,
        player: &mut Player,
        store: &Store,
        ctx: &egui::Context,
        frame: &mut eframe::Frame,
        enabled: bool,
    ) -> Result<bool> {
        let drag =
            player.direct_scrub() && ctx.input(|i| i.pointer.primary_down()) && !player.dirty;
        let source = player.source.as_ref().filter(|p| {
            enabled
                && player.prefs.native_source
                && (drag || player.playing && player.rate > 0.)
                && !player.preroll
                && plain(p)
        });
        let Some(p) = source else {
            if self.active {
                self.stop();
                player.native_picture = None;
                player.dirty = true;
            }
            return Ok(false);
        };
        let fps = p.settings.fps;
        let end = p.end();
        if !self.active || player.dirty {
            let m = &p.media[0];
            let path = store.locate(m, player.prefs.proxies())?;
            let proxy = !m.proxy.is_empty() && path == store.resolve(&m.proxy);
            let id = m.id.clone();
            self.resize(frame, player.prefs.dimensions(p, true))?;
            self.stop();
            player.native_picture = None;
            // Retire any events queued by the old file before issuing a load.
            unsafe { while (*(self.api.wait_event)(self.handle, 0.)).id != 0 {} }
            if !drag {
                player.stop();
                player.playing = true;
            }
            player.dirty = false;
            player.error.clear();
            player.frame = player.frame.clamp(0, end - 1);
            if !drag && player.frame == end - 1 {
                player.frame = 0;
            }
            player.original_ids.clear();
            if !proxy {
                player.original_ids.push(id);
            }
            player.input_label = if proxy {
                "Proxy · mpv"
            } else {
                "Original · mpv"
            };
            player.input_paths = path.display().to_string();
            self.decoder.clear();
            self.generation += 1;
            self.started = Instant::now();
            self.loaded = false;
            self.ready = false;
            self.got_picture = false;
            self.acknowledged = false;
            self.active = true;
            let opts = format!(
                "start={:.9},speed={},pause={}",
                player.frame as f64 / fps,
                if drag { 1. } else { player.rate },
                if drag { "yes" } else { "no" }
            );
            self.command(
                self.generation,
                &[
                    "loadfile",
                    path.to_str().context("Invalid media path")?,
                    "replace",
                    "-1",
                    &opts,
                ],
            )?;
        }
        if drag && self.drag.is_none() {
            self.command(0, &["set", "pause", "yes"])?;
            self.drag = Some((-1, Instant::now(), false));
        }
        if self.events(player, fps, end)? && !drag {
            self.stop();
            player.native_picture = None;
            player.seek(if player.repeat { 0 } else { end - 1 });
            if player.repeat {
                player.toggle();
            }
            return Ok(true);
        }
        if unsafe { (self.api.render_context_update)(self.renderer) } & 1 != 0 {
            self.paint()?;
            if self.loaded && self.acknowledged {
                self.got_picture = true;
            }
        }
        // Keep one decoder open. Coalesce movement while a seek is in flight,
        // then refine a keyframe preview when the pointer comes to rest.
        if drag
            && self.loaded
            && let Some((last, sent, rough)) = self.drag
        {
            let moved = player.frame != last;
            let elapsed = sent.elapsed();
            let refine = rough && !moved && elapsed >= Duration::from_millis(95);
            if (moved || refine)
                && (last < 0
                    || elapsed >= Duration::from_millis(180)
                    || self.ready && elapsed >= Duration::from_millis(32))
            {
                let fast = moved && last >= 0 && (last.abs_diff(player.frame) as f64) > fps * 0.4;
                let flags = if fast {
                    "absolute+keyframes"
                } else {
                    "absolute+exact"
                };
                let seconds = format!("{:.9}", player.frame as f64 / fps);
                self.command(0, &["seek", &seconds, flags])?;
                self.drag = Some((player.frame, Instant::now(), fast));
                self.ready = false;
            }
        }
        if self.got_picture {
            player.native_picture = Some((self.texture.unwrap().1, self.size));
        }
        ensure!(
            self.got_picture || self.started.elapsed() < Duration::from_secs(6),
            "No picture from mpv"
        );
        player.native_status = format!(
            "libmpv · {}",
            match self.decoder.as_str() {
                "" => "Auto",
                "no" => "Software",
                name => name,
            }
        );
        if let Some((path, _)) = player.input_paths.split_once('\n') {
            player.input_paths.truncate(path.len());
        }
        player.input_paths.push('\n');
        player.input_paths.push_str(&player.native_status);
        ctx.request_repaint_after(Duration::from_millis(45));
        Ok(true)
    }
}
impl Drop for Native {
    fn drop(&mut self) {
        unsafe {
            if !self.renderer.is_null() {
                (self.api.render_context_set_update_callback)(self.renderer, None, null_mut());
                (self.api.render_context_free)(self.renderer);
            }
            if let Some(fbo) = self.fbo.take() {
                self.gl.delete_framebuffer(fbo);
            }
            (self.api.terminate_destroy)(self.handle);
        }
    }
}

// Never bypass edits, recording layouts, spherical projection or the audio mix.
pub(crate) fn plain(p: &Project) -> bool {
    let [m] = p.media.as_slice() else {
        return false;
    };
    !m.still
        && m.width > 0
        && !m.raw
        && !m.spherical
        && m.recording.is_none()
        && p.range.is_none()
        && p.end() > 0
        && p.clips.len() == 1 + usize::from(m.audio)
        && p.clips.iter().all(|c| {
            c.media == m.id
                && !c.disabled
                && c.start == 0
                && c.source == 0.
                && c.speed == 1.
                && c.params.is_empty()
                && c.keys.is_empty()
                && c.effects.is_empty()
                && c.fade == 0
                && c.fade_out == 0
                && c.blend == "normal"
                && c.len == (m.duration * p.settings.fps).round().max(1.) as i64
                && p.track(&c.track).is_ok_and(|t| {
                    !t.hidden
                        && !t.mute
                        && !t.solo
                        && t.gain == 0.
                        && t.pan == 0.
                        && matches!(t.kind.as_str(), "video" | "audio")
                })
        })
}
