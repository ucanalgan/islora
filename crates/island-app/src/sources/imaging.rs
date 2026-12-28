//! Pictures made away from the island's thread: small previews of files on the
//! shelf, and pictures saved in another format beside their original.

use crate::i18n::t;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SendError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use island_core::artwork_color::extract_accent;
use island_core::convert::{self, JPG_QUALITY, SMALLER_QUALITY, Target};
use island_core::files::extension;
use windows::Win32::Foundation::{
    E_INVALIDARG, GENERIC_READ, GENERIC_WRITE, HWND, LPARAM, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng,
    GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppPBGRA,
    GUID_WICPixelFormat32bppRGBA, IWICBitmapFrameDecode, IWICBitmapSource, IWICImagingFactory,
    IWICPixelFormatInfo2, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeHighQualityCubic, WICBitmapPaletteTypeMedianCut,
    WICBitmapTransformFlipHorizontal, WICBitmapTransformFlipVertical, WICBitmapTransformOptions,
    WICBitmapTransformRotate0, WICBitmapTransformRotate90, WICBitmapTransformRotate180,
    WICBitmapTransformRotate270, WICBitmapUsePremultipliedAlpha, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::{PROPBAG2, PROPVARIANT};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::{VARIANT, VT_R4, VT_UI2};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SHCreateMemStream, SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{Error, HSTRING, Interface, PWSTR, Result, w};

pub const MSG_IMAGING: u32 = WM_APP + 20;

const MAX_ARTWORK_BYTES: usize = 8 * 1024 * 1024;
const MAX_ARTWORK_EDGE: u32 = 8_192;
const MAX_ARTWORK_PIXELS: u64 = 32_000_000;
const ARTWORK_SAMPLE_MAX_EDGE: u32 = 64;

#[derive(Clone, Debug)]
pub(crate) struct AccentRequest {
    pub generation: u64,
    pub artwork: Arc<[u8]>,
}

pub enum Made {
    Thumbnail {
        path: String,
        picture: Arc<[u8]>,
    },
    Converted(Converted),
    ArtworkAccent {
        request: AccentRequest,
        color: Option<[u8; 3]>,
    },
}

pub struct Converted {
    pub outputs: Vec<String>,
    /// Why the first picture that failed did so.
    pub failure: Option<String>,
    /// A small picture of the first result, for the notice.
    pub preview: Option<Arc<[u8]>>,
}

pub(crate) enum Job {
    Thumbnails { paths: Vec<String>, size: i32 },
    Convert { paths: Vec<String>, target: Target },
    ArtworkAccent,
}

pub struct Imaging {
    jobs: Option<Sender<Job>>,
    pending_accent: Arc<Mutex<Option<AccentRequest>>>,
    receiver: Receiver<Made>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Imaging {
    pub fn new(window: HWND) -> Self {
        let (sender, receiver) = channel();
        let (jobs_tx, jobs_rx) = channel::<Job>();
        let pending_accent = Arc::new(Mutex::new(None));
        let worker_pending = Arc::clone(&pending_accent);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let window_raw = window.0 as isize;
        let worker = std::thread::Builder::new()
            .name("imaging".into())
            .spawn(move || {
                run_worker(
                    window_raw,
                    jobs_rx,
                    worker_pending,
                    sender,
                    worker_stop,
                    create_wic,
                );
            })
            .inspect_err(|error| eprintln!("imaging thread failed to start: {error}"))
            .ok();
        let jobs = worker.is_some().then_some(jobs_tx);
        Self {
            jobs,
            pending_accent,
            receiver,
            stop,
            worker,
        }
    }

    pub fn results(&self) -> Vec<Made> {
        self.receiver.try_iter().collect()
    }

    /// Asks Windows for the pictures Explorer shows of these files, `size`
    /// pixels at most on each side.
    pub fn thumbnails(&self, paths: Vec<String>, size: i32) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Job::Thumbnails { paths, size });
        }
    }

    pub fn convert(
        &self,
        paths: Vec<String>,
        target: Target,
    ) -> std::result::Result<(), SendError<Job>> {
        let job = Job::Convert { paths, target };
        match &self.jobs {
            Some(jobs) => jobs.send(job),
            None => Err(SendError(job)),
        }
    }

    /// Queues an album artwork accent extraction, replacing any unstarted request.
    pub(crate) fn request_accent(&self, request: AccentRequest) -> bool {
        if self.stop.load(Ordering::Acquire) {
            return false;
        }
        let Some(jobs) = &self.jobs else {
            return false;
        };
        let Ok(mut slot) = self.pending_accent.lock() else {
            return false;
        };
        let was_empty = slot.replace(request).is_none();
        drop(slot);
        if was_empty && jobs.send(Job::ArtworkAccent).is_err() {
            if let Ok(mut slot) = self.pending_accent.lock() {
                *slot = None;
            }
            return false;
        }
        true
    }
}

impl Drop for Imaging {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut slot) = self.pending_accent.lock() {
            *slot = None;
        }
        drop(self.jobs.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn take_pending_accent(pending: &Mutex<Option<AccentRequest>>) -> Option<AccentRequest> {
    pending.lock().ok().and_then(|mut slot| slot.take())
}

fn run_worker(
    window: isize,
    inbox: Receiver<Job>,
    pending_accent: Arc<Mutex<Option<AccentRequest>>>,
    sender: Sender<Made>,
    stop: Arc<AtomicBool>,
    mut create_factory: impl FnMut() -> Result<IWICImagingFactory>,
) {
    let work = |wic: &IWICImagingFactory, first| {
        let mut next = Some(first);
        while let Some(job) = next.take() {
            if stop.load(Ordering::Acquire) {
                break;
            }
            match job {
                Job::Thumbnails { paths, size } => {
                    for path in paths {
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        match thumbnail(wic, &path, size) {
                            Ok(picture) => send(
                                &sender,
                                window,
                                Made::Thumbnail {
                                    path,
                                    picture: picture.into(),
                                },
                            ),
                            Err(error) => eprintln!("thumbnail failed: {error}"),
                        }
                    }
                }
                Job::Convert { paths, target } => {
                    let done = convert_all(wic, &paths, target, &stop);
                    if !stop.load(Ordering::Acquire) {
                        send(&sender, window, Made::Converted(done));
                    }
                }
                Job::ArtworkAccent => {
                    if let Some(request) = take_pending_accent(&pending_accent) {
                        let color = sample_artwork_rgba(wic, &request.artwork)
                            .ok()
                            .and_then(|pixels| extract_accent(&pixels));
                        if !stop.load(Ordering::Acquire) {
                            send(&sender, window, Made::ArtworkAccent { request, color });
                        }
                    }
                }
            }
            if stop.load(Ordering::Acquire) {
                break;
            }
            next = inbox.recv().ok();
        }
    };

    // Stay idle until a job arrives, and keep the factory once setup succeeds.
    while let Ok(first) = inbox.recv() {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let is_conversion = matches!(first, Job::Convert { .. });
        let is_accent = matches!(first, Job::ArtworkAccent);
        let Err(error) = with_com(&mut create_factory, |wic| work(wic, first)) else {
            break;
        };
        eprintln!("imaging unavailable: {error}");
        if is_conversion && !stop.load(Ordering::Acquire) {
            send(
                &sender,
                window,
                Made::Converted(Converted {
                    outputs: Vec::new(),
                    failure: Some(
                        crate::i18n::t(
                            "Windows imaging is unavailable",
                            "Windows g\u{f6}r\u{fc}nt\u{fc} i\u{15f}leme bile\u{15f}eni kullan\u{131}lam\u{131}yor",
                        )
                        .to_owned(),
                    ),
                    preview: None,
                }),
            );
        } else if is_accent
            && !stop.load(Ordering::Acquire)
            && let Some(request) = take_pending_accent(&pending_accent)
        {
            send(
                &sender,
                window,
                Made::ArtworkAccent {
                    request,
                    color: None,
                },
            );
        }
    }
}

fn send(sender: &Sender<Made>, window: isize, made: Made) {
    if sender.send(made).is_ok() {
        // SAFETY: Posting a custom message to the app HWND is thread-safe; Windows ignores invalid handles.
        let _ = unsafe { PostMessageW(Some(HWND(window as _)), MSG_IMAGING, WPARAM(0), LPARAM(0)) };
    }
}

fn create_wic() -> Result<IWICImagingFactory> {
    // SAFETY: Called on the worker thread with its STA COM apartment initialized.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// Runs `work` with its own apartment, which the shell and WIC need.
fn with_com(
    create_factory: impl FnOnce() -> Result<IWICImagingFactory>,
    work: impl FnOnce(&IWICImagingFactory),
) -> Result<()> {
    // SAFETY: The worker uses an STA apartment for the factory and its work.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let result = create_factory().map(|wic| work(&wic));
    // SAFETY: COM was initialized successfully on this thread and the factory is released.
    unsafe { CoUninitialize() };
    result
}

fn thumbnail(wic: &IWICImagingFactory, path: &str, size: i32) -> Result<Vec<u8>> {
    // SAFETY: `wic` is a valid STA WIC factory; `HBITMAP` from `GetImage` is deleted via `DeleteObject`
    // after copying into a WIC bitmap; pixel buffers are sized to `stride * height`.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let bitmap = item.GetImage(SIZE { cx: size, cy: size }, SIIGBF_RESIZETOFIT)?;
        let source = wic.CreateBitmapFromHBITMAP(
            bitmap,
            HPALETTE::default(),
            WICBitmapUsePremultipliedAlpha,
        );
        let _ = DeleteObject(bitmap.into());
        let source = source?;

        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        let stride = width * 4;
        let mut pixels = vec![0_u8; (stride * height) as usize];
        source.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
        // Photos often come back with no alpha at all, which would draw as nothing.
        if pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0) {
            pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .for_each(|pixel| pixel[3] = 255);
        }
        let fixed = wic.CreateBitmapFromMemory(
            width,
            height,
            &GUID_WICPixelFormat32bppPBGRA,
            stride,
            &pixels,
        )?;
        encode_png(wic, &fixed.cast()?)
    }
}

/// A PNG of `source` in memory, which the painter decodes like any cover.
fn encode_png(wic: &IWICImagingFactory, source: &IWICBitmapSource) -> Result<Vec<u8>> {
    // SAFETY: `wic` and `source` are valid COM interfaces on this STA thread; `bytes` is
    // allocated to `stat.cbSize` before `stream.Read` fills up to `bytes.len()`.
    unsafe {
        let stream = SHCreateMemStream(None).ok_or_else(Error::empty)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(Error::empty)?;
        frame.Initialize(None)?;
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        frame.SetSize(width, height)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut format)?;
        let ready = converted_to(wic, source, &format)?;
        frame.WriteSource(&ready, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;

        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut bytes = vec![0_u8; stat.cbSize as usize];
        let mut read = 0;
        stream
            .Read(
                bytes.as_mut_ptr().cast(),
                bytes.len() as u32,
                Some(&mut read),
            )
            .ok()?;
        bytes.truncate(read as usize);
        Ok(bytes)
    }
}

fn converted_to(
    wic: &IWICImagingFactory,
    source: &IWICBitmapSource,
    format: &windows::core::GUID,
) -> Result<IWICBitmapSource> {
    // SAFETY: `wic`, `source`, and `format` are valid on this STA thread.
    unsafe {
        let converter = wic.CreateFormatConverter()?;
        converter.Initialize(
            source,
            format,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )?;
        converter.cast()
    }
}

fn convert_all(
    wic: &IWICImagingFactory,
    paths: &[String],
    target: Target,
    stop: &AtomicBool,
) -> Converted {
    let mut done = Converted {
        outputs: Vec::new(),
        failure: None,
        preview: None,
    };
    for path in paths {
        if stop.load(Ordering::Acquire) {
            break;
        }
        match convert_one(wic, path, target) {
            Ok((output, result)) => {
                if done.preview.is_none() {
                    done.preview = preview(wic, &result).ok().map(Arc::from);
                }
                done.outputs.push(output);
            }
            Err(reason) => {
                done.failure.get_or_insert(reason);
            }
        }
    }
    done
}

fn convert_one(
    wic: &IWICImagingFactory,
    path: &str,
    target: Target,
) -> std::result::Result<(String, IWICBitmapSource), String> {
    let unreadable = |error: Error| {
        eprintln!("image read failed: {}", error.code());
        match extension(path).as_str() {
            "heic" | "heif" => t(
                "HEIC needs the HEIF extension of Windows",
                "HEIC için Windows'un HEIF uzantısı gerekli",
            )
            .to_owned(),
            "avif" => t(
                "AVIF needs the AV1 extension of Windows",
                "AVIF için Windows'un AV1 uzantısı gerekli",
            )
            .to_owned(),
            _ => t("Couldn't read the picture", "Görsel okunamadı").to_owned(),
        }
    };
    // SAFETY: `wic` is a valid STA WIC factory on this thread and `HSTRING::from(path)` is NUL-terminated.
    let source = unsafe {
        let decoder = wic
            .CreateDecoderFromFilename(
                &HSTRING::from(path),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(unreadable)?;
        let frame = decoder.GetFrame(0).map_err(unreadable)?;
        prepare(wic, &frame, path, target).map_err(unreadable)?
    };
    let output = convert::output_path(path, target, crate::i18n::current(), |candidate| {
        Path::new(candidate).exists()
    });
    if let Err(error) = write(wic, &source, &output, target) {
        eprintln!("image write failed: {}", error.code());
        let _ = std::fs::remove_file(&output);
        return Err(t("Couldn't write to the folder", "Klasöre yazılamadı").to_owned());
    }
    Ok((output, source))
}

/// The picture upright, at its new size, in the pixels its format takes.
unsafe fn prepare(
    wic: &IWICImagingFactory,
    frame: &IWICBitmapFrameDecode,
    path: &str,
    target: Target,
) -> Result<IWICBitmapSource> {
    // SAFETY: Caller guarantees `wic` and `frame` are valid COM interfaces on this STA thread.
    unsafe {
        let mut source: IWICBitmapSource = frame.cast()?;
        if target == Target::Smaller {
            let (mut width, mut height) = (0, 0);
            source.GetSize(&mut width, &mut height)?;
            let (new_width, new_height) = convert::smaller_size(width, height);
            if (new_width, new_height) != (width, height) {
                let scaler = wic.CreateBitmapScaler()?;
                scaler.Initialize(
                    &source,
                    new_width,
                    new_height,
                    WICBitmapInterpolationModeHighQualityCubic,
                )?;
                source = scaler.cast()?;
            }
        }
        // JPEG and TIFF keep pictures sideways with a note on how to turn them,
        // which a new file would lose. HEIF decoders turn the picture themselves.
        let turn = if matches!(
            extension(path).as_str(),
            "jpg" | "jpeg" | "jpe" | "jfif" | "tif" | "tiff"
        ) {
            turning(orientation(frame))
        } else {
            WICBitmapTransformRotate0
        };
        if turn != WICBitmapTransformRotate0 {
            let rotator = wic.CreateBitmapFlipRotator()?;
            rotator.Initialize(&source, turn)?;
            source = rotator.cast()?;
        }
        if target == Target::Png {
            return converted_to(wic, &source, &GUID_WICPixelFormat32bppBGRA);
        }
        if has_alpha(wic, &source) {
            on_white(wic, &source)
        } else {
            converted_to(wic, &source, &GUID_WICPixelFormat24bppBGR)
        }
    }
}

fn orientation(frame: &IWICBitmapFrameDecode) -> u16 {
    // SAFETY: `frame` is a valid STA COM interface; `PROPVARIANT` union field `uiVal` is only
    // read after confirming `inner.vt == VT_UI2`.
    unsafe {
        let Ok(reader) = frame.GetMetadataQueryReader() else {
            return 1;
        };
        let mut value = PROPVARIANT::default();
        if reader
            .GetMetadataByName(w!("System.Photo.Orientation"), &mut value)
            .is_err()
        {
            return 1;
        }
        let inner = &value.Anonymous.Anonymous;
        if inner.vt == VT_UI2 {
            inner.Anonymous.uiVal
        } else {
            1
        }
    }
}

/// What undoes an EXIF orientation. WIC turns before it flips.
fn turning(orientation: u16) -> WICBitmapTransformOptions {
    let combine = |a: WICBitmapTransformOptions, b: WICBitmapTransformOptions| {
        WICBitmapTransformOptions(a.0 | b.0)
    };
    match orientation {
        2 => WICBitmapTransformFlipHorizontal,
        3 => WICBitmapTransformRotate180,
        4 => WICBitmapTransformFlipVertical,
        5 => combine(WICBitmapTransformRotate90, WICBitmapTransformFlipHorizontal),
        6 => WICBitmapTransformRotate90,
        7 => combine(
            WICBitmapTransformRotate270,
            WICBitmapTransformFlipHorizontal,
        ),
        8 => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

fn has_alpha(wic: &IWICImagingFactory, source: &IWICBitmapSource) -> bool {
    // SAFETY: `wic` and `source` are valid STA COM interfaces.
    unsafe {
        let check = || -> Result<bool> {
            let format = source.GetPixelFormat()?;
            let info: IWICPixelFormatInfo2 = wic.CreateComponentInfo(&format)?.cast()?;
            Ok(info.SupportsTransparency()?.as_bool())
        };
        check().unwrap_or(false)
    }
}

/// JPEG has no transparency. Transparent parts turn white, as they look on a
/// page, instead of whatever colour happens to be stored under them.
fn on_white(wic: &IWICImagingFactory, source: &IWICBitmapSource) -> Result<IWICBitmapSource> {
    // SAFETY: `wic` and `source` are valid STA COM interfaces; `pixels` and `flat` are sized to
    // match `width`, `height`, and `stride`.
    unsafe {
        let straight = converted_to(wic, source, &GUID_WICPixelFormat32bppBGRA)?;
        let (mut width, mut height) = (0, 0);
        straight.GetSize(&mut width, &mut height)?;
        let mut pixels = vec![0_u8; (width * 4 * height) as usize];
        straight.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
        let stride = (width * 3).div_ceil(4) * 4;
        let mut flat = vec![0_u8; (stride * height) as usize];
        for y in 0..height as usize {
            for x in 0..width as usize {
                let from = &pixels[(y * width as usize + x) * 4..][..4];
                let alpha = u32::from(from[3]);
                for channel in 0..3 {
                    let value =
                        (u32::from(from[channel]) * alpha + 255 * (255 - alpha) + 127) / 255;
                    flat[y * stride as usize + x * 3 + channel] = value as u8;
                }
            }
        }
        wic.CreateBitmapFromMemory(width, height, &GUID_WICPixelFormat24bppBGR, stride, &flat)?
            .cast()
    }
}

fn write(
    wic: &IWICImagingFactory,
    source: &IWICBitmapSource,
    output: &str,
    target: Target,
) -> Result<()> {
    // SAFETY: `wic` and `source` are valid STA COM interfaces; `PROPBAG2` points to a static
    // wide string literal and `VARIANT` is initialized with `VT_R4` / `fltVal` before `Write`.
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(output), GENERIC_WRITE.0)?;
        let container = if target == Target::Png {
            GUID_ContainerFormatPng
        } else {
            GUID_ContainerFormatJpeg
        };
        let encoder = wic.CreateEncoder(&container, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.ok_or_else(Error::empty)?;
        if target != Target::Png
            && let Some(options) = &options
        {
            let quality = if target == Target::Smaller {
                SMALLER_QUALITY
            } else {
                JPG_QUALITY
            };
            let name = PROPBAG2 {
                pstrName: PWSTR(w!("ImageQuality").as_ptr().cast_mut()),
                ..Default::default()
            };
            let mut value = VARIANT::default();
            (*value.Anonymous.Anonymous).vt = VT_R4;
            (*value.Anonymous.Anonymous).Anonymous.fltVal = quality;
            options.Write(1, &name, &value)?;
        }
        frame.Initialize(options.as_ref())?;
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        frame.SetSize(width, height)?;
        let mut format = source.GetPixelFormat()?;
        frame.SetPixelFormat(&mut format)?;
        let ready = converted_to(wic, source, &format)?;
        frame.WriteSource(&ready, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    }
}

/// A small PNG of a result, for the notice that says it is done.
fn preview(wic: &IWICImagingFactory, source: &IWICBitmapSource) -> Result<Vec<u8>> {
    const SIDE: u32 = 96;
    // SAFETY: `wic` and `source` are valid STA COM interfaces.
    unsafe {
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        let scale = SIDE as f64 / width.min(height).max(1) as f64;
        let small = |side: u32| ((side as f64 * scale).round() as u32).max(1);
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(
            source,
            small(width),
            small(height),
            WICBitmapInterpolationModeHighQualityCubic,
        )?;
        encode_png(wic, &scaler.cast()?)
    }
}

fn sample_dimensions(width: u32, height: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 || width > MAX_ARTWORK_EDGE || height > MAX_ARTWORK_EDGE {
        return None;
    }
    let pixels = u64::from(width).checked_mul(u64::from(height))?;
    if pixels > MAX_ARTWORK_PIXELS {
        return None;
    }
    if width <= ARTWORK_SAMPLE_MAX_EDGE && height <= ARTWORK_SAMPLE_MAX_EDGE {
        return Some((width, height));
    }
    let max_edge = u64::from(ARTWORK_SAMPLE_MAX_EDGE);
    let (w, h) = if width >= height {
        let scaled_h = (u64::from(height) * max_edge + u64::from(width) / 2) / u64::from(width);
        (ARTWORK_SAMPLE_MAX_EDGE, scaled_h.clamp(1, max_edge) as u32)
    } else {
        let scaled_w = (u64::from(width) * max_edge + u64::from(height) / 2) / u64::from(height);
        (scaled_w.clamp(1, max_edge) as u32, ARTWORK_SAMPLE_MAX_EDGE)
    };
    Some((w, h))
}

/// Decodes the first frame of `encoded` into straight sRGB RGBA pixels, scaled
/// so its longest side is at most 64 pixels without upscaling smaller covers.
pub(crate) fn sample_artwork_rgba(
    wic: &IWICImagingFactory,
    encoded: &[u8],
) -> Result<Vec<[u8; 4]>> {
    if encoded.is_empty() || encoded.len() > MAX_ARTWORK_BYTES {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: `wic` is a valid STA WIC factory; `SHCreateMemStream` copies `encoded`;
    // `stride` and `byte_len` are computed with checked arithmetic before `CopyPixels`.
    unsafe {
        let stream = SHCreateMemStream(Some(encoded)).ok_or_else(Error::empty)?;
        let decoder =
            wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let mut source: IWICBitmapSource = frame.cast()?;
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        let (target_w, target_h) =
            sample_dimensions(width, height).ok_or_else(|| Error::from(E_INVALIDARG))?;
        if (target_w, target_h) != (width, height) {
            let scaler = wic.CreateBitmapScaler()?;
            scaler.Initialize(
                &source,
                target_w,
                target_h,
                WICBitmapInterpolationModeHighQualityCubic,
            )?;
            source = scaler.cast()?;
        }
        let rgba = converted_to(wic, &source, &GUID_WICPixelFormat32bppRGBA)?;
        let stride = target_w
            .checked_mul(4)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
        let byte_len = stride
            .checked_mul(target_h)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
        let mut bytes = vec![0_u8; byte_len];
        rgba.CopyPixels(std::ptr::null(), stride, &mut bytes)?;
        let pixels = bytes.as_chunks::<4>().0.to_vec();
        Ok(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_test_image(
        wic: &IWICImagingFactory,
        width: u32,
        height: u32,
        rgba: &[[u8; 4]],
        container: &windows::core::GUID,
    ) -> Vec<u8> {
        unsafe {
            let raw: Vec<u8> = rgba.iter().flatten().copied().collect();
            let source = wic
                .CreateBitmapFromMemory(
                    width,
                    height,
                    &GUID_WICPixelFormat32bppRGBA,
                    width * 4,
                    &raw,
                )
                .unwrap();
            let stream = SHCreateMemStream(None).unwrap();
            let encoder = wic.CreateEncoder(container, std::ptr::null()).unwrap();
            encoder
                .Initialize(&stream, WICBitmapEncoderNoCache)
                .unwrap();
            let mut frame = None;
            encoder
                .CreateNewFrame(&mut frame, std::ptr::null_mut())
                .unwrap();
            let frame = frame.unwrap();
            frame.Initialize(None).unwrap();
            frame.SetSize(width, height).unwrap();
            let mut format = if *container == GUID_ContainerFormatPng {
                GUID_WICPixelFormat32bppBGRA
            } else {
                GUID_WICPixelFormat24bppBGR
            };
            frame.SetPixelFormat(&mut format).unwrap();
            let ready = converted_to(wic, &source.cast().unwrap(), &format).unwrap();
            frame.WriteSource(&ready, std::ptr::null()).unwrap();
            frame.Commit().unwrap();
            encoder.Commit().unwrap();

            let mut stat = STATSTG::default();
            stream.Stat(&mut stat, STATFLAG_NONAME).unwrap();
            stream.Seek(0, STREAM_SEEK_SET, None).unwrap();
            let mut bytes = vec![0_u8; stat.cbSize as usize];
            let mut read = 0;
            stream
                .Read(
                    bytes.as_mut_ptr().cast(),
                    bytes.len() as u32,
                    Some(&mut read),
                )
                .ok()
                .unwrap();
            bytes.truncate(read as usize);
            bytes
        }
    }

    #[test]
    fn sample_artwork_scales_and_preserves_rgba() {
        with_com(create_wic, |wic| {
            // Large PNG (128x64 -> scaled to 64x32) with pure red and straight alpha.
            let png_big = encode_test_image(
                wic,
                128,
                64,
                &[[220, 40, 20, 200]; 128 * 64],
                &GUID_ContainerFormatPng,
            );
            let samples = sample_artwork_rgba(wic, &png_big).unwrap();
            assert_eq!(samples.len(), 64 * 32);
            let center = samples[16 * 64 + 32];
            // Straight alpha preserves un-premultiplied RGB values (~220, 40, 20, 200).
            assert!(
                center[0] >= 210 && center[1] <= 50 && center[2] <= 30,
                "{center:?}"
            );
            assert!((195..=205).contains(&center[3]), "{center:?}");

            // Small PNG (16x8) is not upscaled.
            let png_small = encode_test_image(
                wic,
                16,
                8,
                &[[10, 200, 30, 255]; 16 * 8],
                &GUID_ContainerFormatPng,
            );
            let small_samples = sample_artwork_rgba(wic, &png_small).unwrap();
            assert_eq!(small_samples.len(), 16 * 8);
            assert_eq!(small_samples[0], [10, 200, 30, 255]);

            // JPEG (96x96 -> scaled to 64x64) with blue tint and full alpha.
            let jpeg = encode_test_image(
                wic,
                96,
                96,
                &[[20, 40, 230, 255]; 96 * 96],
                &GUID_ContainerFormatJpeg,
            );
            let jpeg_samples = sample_artwork_rgba(wic, &jpeg).unwrap();
            assert_eq!(jpeg_samples.len(), 64 * 64);
            let px = jpeg_samples[32 * 64 + 32];
            assert!(
                px[2] > 200 && px[0] < 60 && px[1] < 80 && px[3] == 255,
                "{px:?}"
            );
        })
        .unwrap();
    }

    #[test]
    fn sample_artwork_rejects_malformed_or_oversized() {
        assert_eq!(sample_dimensions(0, 100), None);
        assert_eq!(sample_dimensions(100, 0), None);
        assert_eq!(sample_dimensions(MAX_ARTWORK_EDGE + 1, 64), None);
        assert_eq!(sample_dimensions(64, MAX_ARTWORK_EDGE + 1), None);
        assert_eq!(sample_dimensions(6_000, 6_000), None);
        assert_eq!(sample_dimensions(8_192, 3_906), Some((64, 31)));
        assert_eq!(sample_dimensions(32, 16), Some((32, 16)));
        assert_eq!(sample_dimensions(1000, 1), Some((64, 1)));

        with_com(create_wic, |wic| {
            assert!(sample_artwork_rgba(wic, &[]).is_err());
            assert!(sample_artwork_rgba(wic, b"not a valid image").is_err());
            let oversized = vec![0_u8; MAX_ARTWORK_BYTES + 1];
            assert!(sample_artwork_rgba(wic, &oversized).is_err());
        })
        .unwrap();
    }

    #[test]
    fn accent_mailbox_replaces_pending_requests() {
        let mut red_png = Vec::new();
        let mut green_png = Vec::new();
        let mut blue_png = Vec::new();
        with_com(create_wic, |wic| {
            red_png = encode_test_image(
                wic,
                8,
                8,
                &[[240, 20, 20, 255]; 64],
                &GUID_ContainerFormatPng,
            );
            green_png = encode_test_image(
                wic,
                8,
                8,
                &[[20, 220, 20, 255]; 64],
                &GUID_ContainerFormatPng,
            );
            blue_png = encode_test_image(
                wic,
                8,
                8,
                &[[30, 80, 240, 255]; 64],
                &GUID_ContainerFormatPng,
            );
        })
        .unwrap();

        let art_a: Arc<[u8]> = Arc::from(red_png);
        let art_b: Arc<[u8]> = Arc::from(green_png);
        let art_c: Arc<[u8]> = Arc::from(blue_png);

        // Closed or missing worker rejects requests.
        let (dead_tx, dead_rx) = channel();
        drop(dead_rx);
        let dead_imaging = Imaging {
            jobs: Some(dead_tx),
            pending_accent: Arc::new(Mutex::new(None)),
            receiver: channel().1,
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
        };
        assert!(!dead_imaging.request_accent(AccentRequest {
            generation: 1,
            artwork: Arc::clone(&art_a),
        }));
        assert!(dead_imaging.pending_accent.lock().unwrap().is_none());

        let no_worker = Imaging {
            jobs: None,
            pending_accent: Arc::new(Mutex::new(None)),
            receiver: channel().1,
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
        };
        assert!(!no_worker.request_accent(AccentRequest {
            generation: 1,
            artwork: Arc::clone(&art_a),
        }));

        // COM/WIC setup failure emits a None result for the pending accent request.
        {
            let (jobs, inbox) = channel();
            let pending = Arc::new(Mutex::new(Some(AccentRequest {
                generation: 99,
                artwork: Arc::clone(&art_a),
            })));
            let (sender, results) = channel();
            jobs.send(Job::ArtworkAccent).unwrap();
            drop(jobs);
            run_worker(
                0,
                inbox,
                Arc::clone(&pending),
                sender,
                Arc::new(AtomicBool::new(false)),
                || Err(windows::Win32::Foundation::E_FAIL.into()),
            );
            let received: Vec<_> = results.into_iter().collect();
            let [Made::ArtworkAccent { request, color }] = received.as_slice() else {
                panic!("expected one failed accent result, got {}", received.len());
            };
            assert_eq!(request.generation, 99);
            assert!(Arc::ptr_eq(&request.artwork, &art_a));
            assert_eq!(*color, None);
            assert!(pending.lock().unwrap().is_none());
        }

        // While A is blocked in COM setup, B is queued and replaced by C; only A and C run.
        let (jobs_tx, jobs_rx) = channel();
        let (res_tx, res_rx) = channel();
        let pending = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel();
        let worker_pending = Arc::clone(&pending);
        let worker_stop = Arc::clone(&stop);
        let worker = std::thread::spawn(move || {
            let mut first_call = true;
            run_worker(0, jobs_rx, worker_pending, res_tx, worker_stop, || {
                if first_call {
                    first_call = false;
                    let _ = entered_tx.send(());
                    let _ = release_rx.recv();
                }
                create_wic()
            });
        });

        let imaging = Imaging {
            jobs: Some(jobs_tx),
            pending_accent: Arc::clone(&pending),
            receiver: res_rx,
            stop,
            worker: Some(worker),
        };

        assert!(imaging.request_accent(AccentRequest {
            generation: 1,
            artwork: Arc::clone(&art_a),
        }));
        // Wait until worker has popped the first Job::ArtworkAccent and entered create_factory.
        entered_rx.recv().unwrap();
        // Wait until A is taken? Actually create_factory runs BEFORE take_pending_accent!
        // So sending B then C now replaces A in the mailbox -> only C runs!
        assert!(imaging.request_accent(AccentRequest {
            generation: 2,
            artwork: Arc::clone(&art_b),
        }));
        assert!(imaging.request_accent(AccentRequest {
            generation: 3,
            artwork: Arc::clone(&art_c),
        }));
        release_tx.send(()).unwrap();

        let received = imaging.receiver.recv().unwrap();
        let Made::ArtworkAccent { request, color } = received else {
            panic!("expected ArtworkAccent result");
        };
        assert_eq!(request.generation, 3);
        assert!(Arc::ptr_eq(&request.artwork, &art_c));
        let rgb = color.expect("blue cover should produce an accent");
        assert!(rgb[2] > rgb[0] && rgb[2] > rgb[1], "{rgb:?}");
        assert!(imaging.results().is_empty());

        // Sending a new request after the slot was drained wakes the worker again.
        assert!(imaging.request_accent(AccentRequest {
            generation: 4,
            artwork: Arc::clone(&art_a),
        }));
        let received_d = imaging.receiver.recv().unwrap();
        let Made::ArtworkAccent {
            request: req_d,
            color: color_d,
        } = received_d
        else {
            panic!("expected second ArtworkAccent result");
        };
        assert_eq!(req_d.generation, 4);
        assert!(Arc::ptr_eq(&req_d.artwork, &art_a));
        let rgb_d = color_d.expect("red cover should produce an accent");
        assert!(rgb_d[0] > rgb_d[1] && rgb_d[0] > rgb_d[2], "{rgb_d:?}");
        assert!(imaging.results().is_empty());
        drop(imaging);
    }

    #[test]
    fn imaging_worker_retries_setup_after_a_failed_job() {
        let dir = std::env::temp_dir().join(format!(
            "islora-imaging-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let input = dir.join("source.bmp");
        // A 1x1, 24-bit BMP with one padded scanline.
        std::fs::write(
            &input,
            [
                66, 77, 58, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0,
                1, 0, 24, 0, 0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0, 0, 255, 0,
            ],
        )
        .unwrap();
        let input_path = input.to_str().unwrap().to_owned();
        let (jobs, inbox) = channel();
        let (sender, results) = channel();
        jobs.send(Job::Thumbnails {
            paths: vec![input_path.clone()],
            size: 32,
        })
        .unwrap();
        for _ in 0..2 {
            jobs.send(Job::Convert {
                paths: vec![input_path.clone()],
                target: Target::Png,
            })
            .unwrap();
        }
        drop(jobs);

        let mut attempts = 0;
        run_worker(
            0,
            inbox,
            Arc::new(Mutex::new(None)),
            sender,
            Arc::new(AtomicBool::new(false)),
            || {
                attempts += 1;
                if attempts <= 2 {
                    Err(windows::Win32::Foundation::E_FAIL.into())
                } else {
                    create_wic()
                }
            },
        );

        let output = dir.join("source.png");
        let png = std::fs::read(&output);
        std::fs::remove_file(input).unwrap();
        if output.exists() {
            std::fs::remove_file(&output).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();

        let results: Vec<_> = results.into_iter().collect();
        let [Made::Converted(failed), Made::Converted(succeeded)] = results.as_slice() else {
            panic!(
                "expected two conversion results, received {}",
                results.len()
            );
        };
        assert!(failed.outputs.is_empty());
        assert!(failed.failure.is_some());
        assert!(failed.preview.is_none());
        assert_eq!(succeeded.outputs, [output.to_str().unwrap()]);
        assert!(succeeded.failure.is_none());
        assert!(png.unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn imaging_convert_reports_a_closed_job_channel() {
        let (jobs, inbox) = channel();
        drop(inbox);
        let imaging = Imaging {
            jobs: Some(jobs),
            pending_accent: Arc::new(Mutex::new(None)),
            receiver: channel().1,
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
        };

        assert!(
            imaging
                .convert(vec!["source.bmp".into()], Target::Png)
                .is_err()
        );
    }

    #[test]
    fn imaging_worker_stops_and_joins_cleanly_on_drop() {
        let imaging = Imaging::new(HWND::default());
        assert!(imaging.results().is_empty());
        drop(imaging);
    }
}
