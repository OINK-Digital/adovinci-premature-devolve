//! One native graph per bounded run, with the same frame plan for monitor and export.
use super::*;
use libloading::Library;
use std::{
    ffi::{CString, c_char, c_void},
    io::Write,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

#[repr(C)]
struct Input {
    path: *const c_char,
    start: f64,
    length: f64,
}
type Handle = *mut c_void;
type Interrupt = extern "C" fn(Handle) -> i32;
struct Api {
    open: unsafe extern "C" fn(*const Input, i32, *const c_char, i32, Interrupt, Handle) -> Handle,
    frame: unsafe extern "C" fn(Handle, *mut u8, i32, i32, i32) -> i32,
    hardware: unsafe extern "C" fn(Handle, i32) -> i32,
    close: unsafe extern "C" fn(Handle),
    _library: Library,
}

static API: OnceLock<Option<Api>> = OnceLock::new();
static NO_SCALER: AtomicBool = AtomicBool::new(false);
fn api() -> Option<&'static Api> {
    API.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        let path = exe.parent()?.join(if cfg!(windows) {
            "native/ado-video.dll"
        } else {
            "../Frameworks/ado-video.dylib"
        });
        unsafe {
            // Search the private runtime directory for FFmpeg DLL dependencies.
            #[cfg(windows)]
            let lib: Library = libloading::os::windows::Library::load_with_flags(&path, 0x1100)
                .ok()?
                .into();
            #[cfg(not(windows))]
            let lib = Library::new(path).ok()?;
            Some(Api {
                open: *lib.get(b"ado_open_v1").ok()?,
                frame: *lib.get(b"ado_frame_v1").ok()?,
                hardware: *lib.get(b"ado_hardware_v1").ok()?,
                close: *lib.get(b"ado_close_v1").ok()?,
                _library: lib,
            })
        }
    })
    .as_ref()
}
pub fn native_available() -> bool {
    api().is_some()
}

#[derive(Default)]
pub(super) struct Plan {
    pub times: Vec<(f64, f64)>,
    pub graph: String,
    pub scaled: bool,
}

extern "C" fn cancelled(ptr: Handle) -> i32 {
    unsafe { (&*ptr.cast::<Control>()).cancelled() as i32 }
}

pub(super) struct Session<'a> {
    api: &'static Api,
    handle: Handle,
    width: i32,
    height: i32,
    cancel: &'a Cancel,
    pub inputs: Vec<PictureInput>,
}
impl Drop for Session<'_> {
    fn drop(&mut self) {
        unsafe { (self.api.close)(self.handle) }
    }
}

pub(super) fn open<'a>(
    s: &Store,
    p: &Project,
    o: &Output,
    origin: i64,
    dir: &Path,
    monitor: bool,
    cancel: &'a Cancel,
) -> Result<Session<'a>> {
    let api = api().context("Native runtime missing")?;
    cancel.checkpoint()?;
    // No global chdir. Assets that use graph-relative files stay on the CLI backend.
    for x in p
        .clips
        .iter()
        .filter(|x| !x.disabled && x.start < o.end && x.end() > o.start)
    {
        let t = p.track(&x.track)?;
        if t.kind == "audio" || t.hidden {
            continue;
        }
        ensure!(
            x.speed >= 0. && x.paint.is_empty(),
            "Reverse or painted layer"
        );
        if t.kind == "video" {
            let m = p.asset(&x.media)?;
            ensure!(
                !m.still && !m.raw && !m.spherical && m.matte.is_empty(),
                "Special source"
            );
        }
    }
    let mut plan = Plan::default();
    let mut inputs = make_graph(
        s,
        p,
        o,
        dir,
        &mut ff(),
        if monitor { "png" } else { "video" },
        origin,
        monitor.then_some(playback::Decode::Cpu),
        Some(&mut plan),
    )?;
    ensure!(
        !inputs.is_empty() && inputs.len() <= 8 && inputs.len() == plan.times.len(),
        "Compatibility graph"
    );
    // The CLI uses a per-process cwd. Resolve only our generated asset names in
    // the native graph, preserving FFmpeg's two levels of option escaping.
    let prefix = dir
        .to_str()
        .context("Invalid render directory")?
        .replace('\\', "/");
    ensure!(
        dir.is_absolute()
            && !prefix.contains(['\'', '=', '\n', '\r'])
            && !prefix.starts_with("//?/"),
        "Unsupported render directory"
    );
    let escaped = prefix.replace(':', "\\:");
    for key in ["sendcmd=f=", "lut3d=file=", "textfile=", "fontfile="] {
        plan.graph = plan.graph.replace(key, &format!("{key}'{escaped}/'"));
    }
    let fmt = if monitor {
        "rgb24"
    } else if o.codec == "prores_ks" {
        "yuv422p10le"
    } else {
        "yuv420p"
    };
    let graph = CString::new(format!("{};[v]format={fmt}[out]", plan.graph))?;
    let paths = inputs
        .iter()
        .map(|i| Ok(CString::new(i.path.to_str().context("Media path")?)?))
        .collect::<Result<Vec<_>>>()?;
    let sources = paths
        .iter()
        .zip(&plan.times)
        .map(|(path, &(start, length))| Input {
            path: path.as_ptr(),
            start,
            length,
        })
        .collect::<Vec<_>>();
    let handle = unsafe {
        (api.open)(
            sources.as_ptr(),
            sources.len() as i32,
            graph.as_ptr(),
            i32::from(monitor || o.hw_decode),
            cancelled,
            std::sync::Arc::as_ptr(cancel).cast_mut().cast(),
        )
    };
    if handle.is_null() && plan.scaled && !cancel.cancelled() {
        NO_SCALER.store(true, Ordering::Relaxed);
    }
    ensure!(!handle.is_null(), "Native graph initialization failed");
    for (idx, input) in inputs.iter_mut().enumerate() {
        let hw = unsafe { (api.hardware)(handle, idx as i32) } != 0;
        input.decode = match (hw, cfg!(windows), plan.scaled) {
            (true, true, true) => "Native D3D11VA · libplacebo graph",
            (true, false, true) => "Native VideoToolbox · libplacebo graph",
            (true, true, false) => "Native D3D11VA",
            (true, false, false) => "Native VideoToolbox",
            (false, _, true) => "Native CPU · libplacebo graph",
            (false, _, false) => "Native CPU",
        };
    }
    Ok(Session {
        api,
        handle,
        width: o.width as i32,
        height: o.height as i32,
        cancel,
        inputs,
    })
}
pub(super) fn scaler_enabled() -> bool {
    !NO_SCALER.load(Ordering::Relaxed)
}
impl Session<'_> {
    pub fn next(&mut self, buf: &mut [u8]) -> Result<()> {
        self.cancel.checkpoint()?;
        let len = i32::try_from(buf.len())?;
        let rc = unsafe {
            (self.api.frame)(self.handle, buf.as_mut_ptr(), len, self.width, self.height)
        };
        ensure!(rc == len, "Native frame returned {rc}, expected {len}");
        Ok(())
    }
    pub fn finish(&mut self) -> Result<()> {
        self.cancel.checkpoint()?;
        let mut byte = 0;
        ensure!(
            unsafe { (self.api.frame)(self.handle, &mut byte, 1, self.width, self.height) } == 0,
            "Unexpected native stream length"
        );
        Ok(())
    }
}

pub(super) fn encode(
    s: &Store,
    p: &Project,
    o: &Output,
    origin: i64,
    dir: &Path,
    name: &str,
    count: i64,
    cancel: &Cancel,
    mut tick: impl FnMut(i64),
) -> Result<()> {
    use std::process::Stdio;
    let mut session = open(s, p, o, origin, dir, false, cancel)?;
    let prores = o.codec == "prores_ks";
    let format = if prores { "yuv422p10le" } else { "yuv420p" };
    let mut c = ff();
    c.current_dir(dir).args([
        "-f",
        "rawvideo",
        "-pixel_format",
        format,
        "-video_size",
        &format!("{}x{}", o.width, o.height),
        "-framerate",
        &o.fps.to_string(),
        "-i",
        "pipe:0",
        "-c:v",
        &o.codec,
        "-pix_fmt",
        format,
    ]);
    rate_control(&mut c, o);
    let log = tempfile::tempfile()?;
    let mut buf = vec![0; o.width as usize * o.height as usize * if prores { 8 } else { 3 } / 2];
    let mut child = c
        .arg(name)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(log.try_clone()?)
        .spawn()?;
    let mut pipe = child.stdin.take().context("Missing native encoder pipe")?;
    let sent = std::thread::scope(|scope| -> Result<()> {
        let waiter = scope.spawn(move || crate::media::wait_for_command(child, log, cancel, || {}));
        let write = (|| -> Result<()> {
            for i in 0..count {
                session.next(&mut buf)?;
                pipe.write_all(&buf)?;
                tick(i + 1);
            }
            session.finish()
        })();
        drop(pipe);
        waiter
            .join()
            .map_err(|_| anyhow::anyhow!("Native encoder stopped"))??;
        write
    });
    sent
}
