use std::cell::{Cell, RefCell};
use std::sync::Arc;

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use super::icons::{self, Paint, Part, Point, Segment, Symbol};
use crate::platform::accessibility;

use windows::Foundation::Size;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::UI::Composition::{CompositionDrawingSurface, CompositionGraphicsDevice, Compositor};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Foundation::{HMODULE, POINT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_FILL_MODE_ALTERNATE, D2D1_FILL_MODE_WINDING, D2D1_GRADIENT_STOP,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT,
    D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE_ROUND,
    D2D1_COMBINE_MODE_INTERSECT, D2D1_DASH_STYLE_CUSTOM, D2D1_DEFAULT_FLATTENING_TOLERANCE,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1Bitmap, ID2D1Brush,
    ID2D1DeviceContext, ID2D1Factory1,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINE_JOIN_ROUND,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, ID2D1Factory, ID2D1GradientStopCollection,
    ID2D1LinearGradientBrush, ID2D1PathGeometry, ID2D1RenderTarget, ID2D1SolidColorBrush,
    ID2D1StrokeStyle,
};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeHighQualityCubic,
    WICBitmapPaletteTypeMedianCut, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorInterop,
};
use windows::core::{Error, Interface, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use island_core::qr::{QUIET_ZONE, QrMatrix};

const TEXT_FONT: PCWSTR = w!("Segoe UI Variable Text");
const ICON_FONT: PCWSTR = w!("Segoe Fluent Icons");
const LOCALE: PCWSTR = w!("tr-tr");

#[derive(Clone, Copy)]
pub enum Align {
    Leading,
    Center,
    Trailing,
}

impl Align {
    fn dwrite(self) -> DWRITE_TEXT_ALIGNMENT {
        match self {
            Align::Leading => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::Trailing => DWRITE_TEXT_ALIGNMENT_TRAILING,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Font {
    Text,
    Icons,
}

/// All coordinates below are in pixels relative to the surface.
#[derive(Clone, Copy)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Bounds {
    fn rect(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.width,
            bottom: self.y + self.height,
        }
    }
}

pub struct TextRun<'a> {
    pub text: &'a str,
    pub bounds: Bounds,
    pub size: f32,
    pub bold: bool,
    pub opacity: f32,
    pub align: Align,
    pub font: Font,
    /// Gives every digit the same width, or a centred countdown would twitch.
    pub even_digits: bool,
}

/// A rounded bar, used for the progress track and its fill.
pub struct BarRun {
    pub bounds: Bounds,
    pub opacity: f32,
    /// White when no RGB colour is given.
    pub rgb: Option<[u8; 3]>,
}

/// A coloured shape, drawn below everything else. Colours are red, green, blue
/// and opacity, each from 0 to 1.
pub struct ShapeRun {
    pub bounds: Bounds,
    pub radius: f32,
    pub fill: [f32; 4],
    pub border: Option<([f32; 4], f32)>,
}

pub struct SymbolRun {
    pub symbol: Symbol,
    pub bounds: Bounds,
    pub color: [f32; 4],
    /// From this height down the symbol lies in bright liquid and has this colour.
    pub dipped: Option<(f32, [f32; 4])>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropKind {
    Clear,
    Lit,
    Main,
}

pub struct DropRun {
    pub bounds: Bounds,
    pub radius: f32,
    /// Pixels per DIP, for the rim and the liquid highlight.
    pub scale: f32,
    pub tint: [f32; 3],
    pub kind: DropKind,
    pub level: Option<f32>,
    pub accent: Option<[u8; 3]>,
    /// Keeps the accent as bright as it is, for a dark symbol instead of a white one.
    pub bright: bool,
}

/// Where the surface of the liquid crosses the middle of a drop.
pub fn liquid_line(bounds: Bounds, scale: f32, level: f32) -> f32 {
    bounds.y + bounds.height * (1. - level) - 0.7 * liquid_rise(bounds, scale)
}

/// How far the surface of the liquid bulges up.
fn liquid_rise(bounds: Bounds, scale: f32) -> f32 {
    (5. * scale).min(bounds.height * 0.12).max(0.)
}

/// A line along the inside of a rounded rectangle, from the middle of its top
/// edge clockwise to `fraction` of the way round. With `dash` it goes all the
/// way round in dashes this many line widths long.
pub struct OutlineRun {
    pub bounds: Bounds,
    pub radius: f32,
    pub width: f32,
    pub color: [f32; 4],
    pub fraction: f32,
    pub dash: Option<f32>,
    /// Leaves out the top edge, which a notch shares with the screen, and
    /// runs from its top right corner round to its top left one instead.
    pub open_top: bool,
}

/// A code for a phone to scan, dark on white, as large as fits in `bounds`.
pub struct CodeRun<'a> {
    pub bounds: Bounds,
    pub code: &'a QrMatrix,
}

/// A circle filled clockwise from the top to `fraction`, from 0 to 1.
pub struct RingRun {
    pub center_x: f32,
    pub center_y: f32,
    pub radius: f32,
    pub width: f32,
    pub fraction: f32,
    pub opacity: f32,
    pub track_color: Option<[f32; 3]>,
}

/// A square image, cropped to fill its bounds, as covers usually are shown.
pub struct ImageRun<'a> {
    pub encoded: &'a Arc<[u8]>,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub radius: f32,
}

#[derive(Default)]
pub struct Painting<'a> {
    pub shapes: Vec<ShapeRun>,
    /// Shapes kept inside a rounded rectangle and its radius, drawn after the
    /// others. The island clips its content itself; other targets need this.
    pub clipped: Vec<(ShapeRun, Bounds, f32)>,
    pub drops: Vec<DropRun>,
    pub symbols: Vec<SymbolRun>,
    pub outlines: Vec<OutlineRun>,
    pub codes: Vec<CodeRun<'a>>,
    pub texts: Vec<TextRun<'a>>,
    /// Text in a colour of its own, red, green and blue from 0 to 1.
    pub colored: Vec<(TextRun<'a>, [f32; 3])>,
    pub bars: Vec<BarRun>,
    pub rings: Vec<RingRun>,
    pub images: Vec<ImageRun<'a>>,
    /// Centred captions whose text is made while painting.
    pub owned_labels: Vec<(String, Bounds)>,
    /// Centred generated captions with a feature-specific text colour.
    pub owned_colored_labels: Vec<(String, Bounds, [f32; 3])>,
    /// Styled generated text runs (same typography options as `TextRun`).
    pub owned_texts: Vec<(String, Bounds, f32, bool, f32, Align)>,
}

struct DecodedImage {
    encoded: Arc<[u8]>,
    size: u32,
    bitmap: ID2D1Bitmap,
}

struct SymbolGeometry {
    parts: Vec<(ID2D1PathGeometry, Paint)>,
    stroke: Option<ID2D1StrokeStyle>,
}

/// Draws into composition surfaces.
///
/// Uses the WARP software device on purpose. Content changes rarely, so a GPU
/// device would only buy memory use: loading the display driver costs about
/// 45 MB of private memory, and on hybrid laptops can wake the discrete GPU.
pub struct Painter {
    graphics: Option<CompositionGraphicsDevice>,
    dwrite: IDWriteFactory,
    wic: IWICImagingFactory,
    /// The last cover, since the expanded view repaints once a second.
    decoded: RefCell<Option<DecodedImage>>,
    /// Made by the factory they are kept with, and of no use to another one.
    symbols: RefCell<(Option<ID2D1Factory>, HashMap<Symbol, SymbolGeometry>)>,
    /// Active Windows text scale factor applied to `Font::Text` runs.
    text_scale: Cell<f32>,
}

impl Painter {
    pub fn new(compositor: &Compositor) -> Result<Self> {
        unsafe {
            let mut d3d: Option<ID3D11Device> = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                None,
            )?;
            let d3d = d3d.ok_or_else(Error::empty)?;
            let dxgi: IDXGIDevice = d3d.cast()?;

            let d2d: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let device = d2d.CreateDevice(&dxgi)?;

            let interop: ICompositorInterop = compositor.cast()?;
            let graphics = interop.CreateGraphicsDevice(&device)?;
            let dwrite = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let wic = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let initial_scale =
                accessibility::text_scale_factor().clamp(1.0, accessibility::ISLAND_MAX_TEXT_SCALE);
            Ok(Self {
                graphics: Some(graphics),
                dwrite,
                wic,
                decoded: RefCell::new(None),
                symbols: RefCell::default(),
                text_scale: Cell::new(initial_scale),
            })
        }
    }

    #[cfg(test)]
    pub fn render_layers_to_png(
        width: u32,
        height: u32,
        bg: [f32; 4],
        layers: &[(&Painting, f32, f32)],
        out_path: &str,
    ) -> Result<()> {
        use windows::Win32::Foundation::GENERIC_WRITE;
        use windows::Win32::Graphics::Direct2D::Common::{
            D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
        };
        use windows::Win32::Graphics::Direct2D::{
            D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        };
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
        use windows::Win32::Graphics::Imaging::{
            GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad,
            WICBitmapEncoderNoCache,
        };
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        use windows::core::HSTRING;

        // SAFETY: Initializes STA COM for headless software D2D/WIC rendering to a PNG file.
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let result = (|| -> Result<()> {
                let d2d: ID2D1Factory1 =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                let dwrite = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
                let wic: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                let painter = Self {
                    graphics: None,
                    dwrite,
                    wic: wic.clone(),
                    decoded: RefCell::new(None),
                    symbols: RefCell::default(),
                    text_scale: Cell::new(1.0),
                };
                let bitmap = wic.CreateBitmap(
                    width,
                    height,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapCacheOnLoad,
                )?;
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    ..Default::default()
                };
                let target = d2d.CreateWicBitmapRenderTarget(&bitmap, &props)?;
                let dc: ID2D1DeviceContext = target.cast()?;
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F {
                    r: bg[0],
                    g: bg[1],
                    b: bg[2],
                    a: bg[3],
                }));
                dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                for (painting, ox, oy) in layers {
                    dc.SetTransform(&Matrix3x2::translation(*ox, *oy));
                    painter.draw_on(&dc, painting)?;
                }
                dc.SetTransform(&Matrix3x2::identity());
                dc.EndDraw(None, None)?;

                let stream = wic.CreateStream()?;
                stream.InitializeFromFilename(&HSTRING::from(out_path), GENERIC_WRITE.0)?;
                let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
                encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
                let mut frame = None;
                encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
                let frame = frame.ok_or_else(Error::empty)?;
                frame.Initialize(None)?;
                frame.SetSize(width, height)?;
                let mut format = GUID_WICPixelFormat32bppPBGRA;
                frame.SetPixelFormat(&mut format)?;
                frame.WriteSource(&bitmap, std::ptr::null())?;
                frame.Commit()?;
                encoder.Commit()
            })();
            if com {
                CoUninitialize();
            }
            result
        }
    }

    pub fn text_scale(&self) -> f32 {
        self.text_scale.get()
    }

    pub fn set_text_scale(&self, scale: f32) {
        self.text_scale
            .set(scale.clamp(1.0, accessibility::MAX_SYSTEM_TEXT_SCALE));
    }

    pub fn create_surface(&self, width: f32, height: f32) -> Result<CompositionDrawingSurface> {
        self.graphics
            .as_ref()
            .ok_or_else(Error::empty)?
            .CreateDrawingSurface(
                Size {
                    Width: width,
                    Height: height,
                },
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                DirectXAlphaMode::Premultiplied,
            )
    }

    pub fn draw(&self, surface: &CompositionDrawingSurface, painting: &Painting) -> Result<()> {
        unsafe {
            let interop: ICompositionDrawingSurfaceInterop = surface.cast()?;
            let mut offset = POINT::default();
            let dc: ID2D1DeviceContext = interop.BeginDraw(None, &mut offset)?;

            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            dc.SetTransform(&Matrix3x2::translation(offset.x as f32, offset.y as f32));
            // ClearType needs an opaque background, which this surface lacks.
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let result = self.draw_all(&dc, painting);
            interop.EndDraw()?;
            result
        }
    }

    /// Paints on a target of its own, such as a window, for which the caller
    /// starts and ends the drawing.
    pub fn draw_on(&self, dc: &ID2D1DeviceContext, painting: &Painting) -> Result<()> {
        unsafe { self.draw_all(dc, painting) }
    }

    pub fn forget_images(&self) {
        self.decoded.borrow_mut().take();
    }

    /// How wide a line of text is at `size`, in the same units.
    pub fn measure(&self, text: &str, size: f32, bold: bool) -> Result<f32> {
        const ROOMY: f32 = 4096.0;
        let bounds = Bounds {
            x: 0.0,
            y: 0.0,
            width: ROOMY,
            height: ROOMY,
        };
        let run = TextRun {
            text,
            bounds,
            size,
            bold,
            opacity: 1.0,
            align: Align::Leading,
            font: Font::Text,
            even_digits: false,
        };
        let format = self.format(&run)?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            let layout = self
                .dwrite
                .CreateTextLayout(&utf16, &format, ROOMY, ROOMY)?;
            layout.GetMetrics(&mut metrics)?;
        }
        Ok(metrics.widthIncludingTrailingWhitespace)
    }

    unsafe fn draw_all(&self, dc: &ID2D1DeviceContext, painting: &Painting) -> Result<()> {
        for shape in &painting.shapes {
            let color = |[r, g, b, a]: [f32; 4]| D2D1_COLOR_F { r, g, b, a };
            let rounded = D2D1_ROUNDED_RECT {
                rect: shape.bounds.rect(),
                radiusX: shape.radius,
                radiusY: shape.radius,
            };
            unsafe {
                dc.FillRoundedRectangle(
                    &rounded,
                    &dc.CreateSolidColorBrush(&color(shape.fill), None)?,
                );
                if let Some((border, width)) = shape.border {
                    dc.DrawRoundedRectangle(
                        &rounded,
                        &dc.CreateSolidColorBrush(&color(border), None)?,
                        width,
                        None,
                    );
                }
            }
        }
        for (shape, outer, radius) in &painting.clipped {
            unsafe { self.draw_clipped(dc, shape, *outer, *radius)? };
        }
        for drop in &painting.drops {
            draw_drop(dc, drop)?;
        }
        for symbol in &painting.symbols {
            self.draw_symbol(dc, symbol)?;
        }
        for outline in &painting.outlines {
            unsafe { self.draw_outline(dc, outline)? };
        }
        for code in &painting.codes {
            unsafe { self.draw_code(dc, code)? };
        }
        for bar in &painting.bars {
            let [r, g, b] = bar.rgb.unwrap_or([255; 3]);
            let color = D2D1_COLOR_F {
                r: f32::from(r) / 255.0,
                g: f32::from(g) / 255.0,
                b: f32::from(b) / 255.0,
                a: bar.opacity,
            };
            let radius = bar.bounds.height / 2.0;
            let rounded = D2D1_ROUNDED_RECT {
                rect: bar.bounds.rect(),
                radiusX: radius,
                radiusY: radius,
            };
            unsafe {
                let brush = dc.CreateSolidColorBrush(&color, None)?;
                dc.FillRoundedRectangle(&rounded, &brush);
            }
        }
        for ring in &painting.rings {
            unsafe { self.draw_ring(dc, ring)? };
        }
        for image in &painting.images {
            // A cover that fails to decode is not worth losing the text for.
            if let Err(error) = unsafe { self.draw_image(dc, image) } {
                eprintln!("artwork failed: {error}");
            }
        }
        let white = painting.texts.iter().map(|run| (run, [1.0, 1.0, 1.0]));
        let colored = painting.colored.iter().map(|(run, color)| (run, *color));
        for (run, [r, g, b]) in white.chain(colored) {
            let format = self.format(run)?;
            let color = D2D1_COLOR_F {
                r,
                g,
                b,
                a: run.opacity,
            };
            let utf16: Vec<u16> = run.text.encode_utf16().collect();
            unsafe {
                let brush = dc.CreateSolidColorBrush(&color, None)?;
                if run.even_digits {
                    self.draw_even_digits(dc, run, &utf16, &format, &brush.cast()?)?;
                } else {
                    dc.DrawText(
                        &utf16,
                        &format,
                        &run.bounds.rect(),
                        &brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
        }
        let labels = painting
            .owned_labels
            .iter()
            .map(|(text, bounds)| (text, bounds, [1.0; 3]));
        let colored_labels = painting
            .owned_colored_labels
            .iter()
            .map(|(text, bounds, color)| (text, bounds, *color));
        for (text, bounds, [r, g, b]) in labels.chain(colored_labels) {
            let run = TextRun {
                text,
                bounds: *bounds,
                size: bounds.height * 0.36,
                bold: true,
                opacity: 1.0,
                align: Align::Center,
                font: Font::Text,
                even_digits: false,
            };
            let format = self.format(&run)?;
            let color = D2D1_COLOR_F {
                r,
                g,
                b,
                a: run.opacity,
            };
            let utf16: Vec<u16> = run.text.encode_utf16().collect();
            unsafe {
                let brush = dc.CreateSolidColorBrush(&color, None)?;
                dc.DrawText(
                    &utf16,
                    &format,
                    &run.bounds.rect(),
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
        for (text, bounds, size, bold, opacity, align) in &painting.owned_texts {
            let run = TextRun {
                text,
                bounds: *bounds,
                size: *size,
                bold: *bold,
                opacity: *opacity,
                align: *align,
                font: Font::Text,
                even_digits: false,
            };
            let format = self.format(&run)?;
            let color = D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: run.opacity,
            };
            let utf16: Vec<u16> = run.text.encode_utf16().collect();
            unsafe {
                let brush = dc.CreateSolidColorBrush(&color, None)?;
                dc.DrawText(
                    &utf16,
                    &format,
                    &run.bounds.rect(),
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
        Ok(())
    }

    /// Drawing with the font's own feature needs a layout, unlike plain text.
    unsafe fn draw_even_digits(
        &self,
        dc: &ID2D1DeviceContext,
        run: &TextRun,
        utf16: &[u16],
        format: &IDWriteTextFormat,
        brush: &ID2D1Brush,
    ) -> Result<()> {
        let bounds = run.bounds;
        let feature = DWRITE_FONT_FEATURE {
            nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
            parameter: 1,
        };
        let whole = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: utf16.len() as u32,
        };
        unsafe {
            let layout =
                self.dwrite
                    .CreateTextLayout(utf16, format, bounds.width, bounds.height)?;
            let typography = self.dwrite.CreateTypography()?;
            typography.AddFontFeature(feature)?;
            layout.SetTypography(&typography, whole)?;
            let origin = Vector2 {
                X: bounds.x,
                Y: bounds.y,
            };
            dc.DrawTextLayout(origin, &layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        Ok(())
    }

    unsafe fn draw_clipped(
        &self,
        dc: &ID2D1DeviceContext,
        shape: &ShapeRun,
        outer: Bounds,
        radius: f32,
    ) -> Result<()> {
        let [r, g, b, a] = shape.fill;
        unsafe {
            let factory = dc.GetFactory()?;
            let rounded = D2D1_ROUNDED_RECT {
                rect: outer.rect(),
                radiusX: radius,
                radiusY: radius,
            };
            let within = factory.CreateRoundedRectangleGeometry(&rounded)?;
            let part = factory.CreateRectangleGeometry(&shape.bounds.rect())?;
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            within.CombineWithGeometry(
                &part,
                D2D1_COMBINE_MODE_INTERSECT,
                None,
                D2D1_DEFAULT_FLATTENING_TOLERANCE,
                &sink,
            )?;
            sink.Close()?;
            let brush = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a }, None)?;
            dc.FillGeometry(&path, &brush, None);
        }
        Ok(())
    }

    fn draw_symbol(&self, dc: &ID2D1DeviceContext, run: &SymbolRun) -> Result<()> {
        if run.bounds.width <= 0. || run.bounds.height <= 0. {
            return Ok(());
        }
        let key = if run.symbol.mirrored() {
            Symbol::Next
        } else {
            run.symbol
        };
        let mut cache = self.symbols.borrow_mut();
        let (made_by, cache) = &mut *cache;
        // SAFETY: The geometries come from the factory of this target.
        unsafe {
            let factory = dc.GetFactory()?;
            if made_by.as_ref() != Some(&factory) {
                cache.clear();
                *made_by = Some(factory.clone());
            }
            let symbol = match cache.entry(key) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let parts = key
                        .parts()
                        .iter()
                        .map(|part| Ok((symbol_path(&factory, part)?, part.paint)))
                        .collect::<Result<Vec<_>>>()?;
                    let stroke = parts
                        .iter()
                        .any(|(_, paint)| matches!(paint, Paint::Stroke(_)))
                        .then(|| symbol_stroke(&factory))
                        .transpose()?;
                    entry.insert(SymbolGeometry { parts, stroke })
                }
            };
            let brush = dc.CreateSolidColorBrush(&rgba(run.color), None)?;
            let dipped = run
                .dipped
                .map(|(line, color)| {
                    dc.CreateSolidColorBrush(&rgba(color), None)
                        .map(|brush| (line, brush))
                })
                .transpose()?;
            let mut old = Matrix3x2::identity();
            dc.GetTransform(&mut old);
            let fit = symbol_transform(run.symbol, run.bounds) * old;
            let paint = |brush: &ID2D1SolidColorBrush| {
                dc.SetTransform(&fit);
                for (path, paint) in &symbol.parts {
                    match paint {
                        Paint::Stroke(width) => {
                            dc.DrawGeometry(path, brush, *width, symbol.stroke.as_ref())
                        }
                        _ => dc.FillGeometry(path, brush, None),
                    }
                }
                dc.SetTransform(&old);
            };
            if let Some((line, brush_below)) = dipped {
                let whole = run.bounds.rect();
                for (top, bottom, brush) in [
                    (whole.top, line.clamp(whole.top, whole.bottom), &brush),
                    (
                        line.clamp(whole.top, whole.bottom),
                        whole.bottom,
                        &brush_below,
                    ),
                ] {
                    if bottom > top {
                        let part = D2D_RECT_F {
                            top,
                            bottom,
                            ..whole
                        };
                        dc.PushAxisAlignedClip(&part, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        paint(brush);
                        dc.PopAxisAlignedClip();
                    }
                }
            } else {
                paint(&brush);
            }
            dc.SetTransform(&old);
        }
        Ok(())
    }

    unsafe fn draw_outline(&self, dc: &ID2D1DeviceContext, outline: &OutlineRun) -> Result<()> {
        if outline.fraction <= 0.0 || outline.width <= 0.0 {
            return Ok(());
        }
        let half = outline.width / 2.0;
        let (left, top) = (outline.bounds.x + half, outline.bounds.y + half);
        let (right, bottom) = (
            outline.bounds.x + outline.bounds.width - half,
            outline.bounds.y + outline.bounds.height - half,
        );
        let radius =
            (outline.radius - half).clamp(0.0, ((right - left).min(bottom - top) / 2.0).max(0.0));
        let middle = (left + right) / 2.0;
        let corner = |x: f32, y: f32| D2D1_ARC_SEGMENT {
            point: Vector2 { X: x, Y: y },
            size: D2D_SIZE_F {
                width: radius,
                height: radius,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        };
        let point = |x: f32, y: f32| Vector2 { X: x, Y: y };
        unsafe {
            let factory = dc.GetFactory()?;
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            let around = if outline.open_top {
                sink.BeginFigure(point(right, top), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLine(point(right, bottom - radius));
                sink.AddArc(&corner(right - radius, bottom));
                sink.AddLine(point(left + radius, bottom));
                sink.AddArc(&corner(left, bottom - radius));
                sink.AddLine(point(left, top));
                let straight = 2.0 * (bottom - top - radius) + (right - left - 2.0 * radius);
                straight + std::f32::consts::PI * radius
            } else {
                sink.BeginFigure(point(middle, top), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLine(point(right - radius, top));
                sink.AddArc(&corner(right, top + radius));
                sink.AddLine(point(right, bottom - radius));
                sink.AddArc(&corner(right - radius, bottom));
                sink.AddLine(point(left + radius, bottom));
                sink.AddArc(&corner(left, bottom - radius));
                sink.AddLine(point(left, top + radius));
                sink.AddArc(&corner(left + radius, top));
                sink.AddLine(point(middle, top));
                let straight =
                    2.0 * (right - left - 2.0 * radius) + 2.0 * (bottom - top - 2.0 * radius);
                straight + std::f32::consts::TAU * radius
            };
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            // Dash lengths count in line widths.
            let (dashes, cap) = match outline.dash {
                Some(dash) => (vec![dash, dash * 0.8], D2D1_CAP_STYLE_FLAT),
                None if outline.fraction >= 0.999 => (Vec::new(), D2D1_CAP_STYLE_FLAT),
                None => (
                    vec![
                        around * outline.fraction / outline.width,
                        around / outline.width + 4.0,
                    ],
                    D2D1_CAP_STYLE_ROUND,
                ),
            };
            let properties = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: cap,
                endCap: cap,
                dashCap: cap,
                dashStyle: if dashes.is_empty() {
                    Default::default()
                } else {
                    D2D1_DASH_STYLE_CUSTOM
                },
                ..Default::default()
            };
            let stroke = factory.CreateStrokeStyle(
                &properties,
                (!dashes.is_empty()).then_some(dashes.as_slice()),
            )?;
            let [r, g, b, a] = outline.color;
            let brush = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a }, None)?;
            dc.DrawGeometry(&path, &brush, outline.width, &stroke);
        }
        Ok(())
    }

    /// Modules are drawn on whole pixels without smoothing, as soft edges
    /// between them make a code harder for a camera to read.
    unsafe fn draw_code(&self, dc: &ID2D1DeviceContext, run: &CodeRun) -> Result<()> {
        let modules = run.code.size() + QUIET_ZONE * 2;
        let module = (run.bounds.width.min(run.bounds.height) / modules as f32)
            .floor()
            .max(1.0);
        let side = module * modules as f32;
        let left = (run.bounds.x + (run.bounds.width - side) / 2.0).round();
        let top = (run.bounds.y + (run.bounds.height - side) / 2.0).round();
        unsafe {
            let paper = dc.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                None,
            )?;
            let card = Bounds {
                x: left,
                y: top,
                width: side,
                height: side,
            }
            .rect();
            dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: card,
                    radiusX: module * 1.5,
                    radiusY: module * 1.5,
                },
                &paper,
            );
            let ink = dc.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                },
                None,
            )?;
            dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            for y in 0..run.code.size() {
                let row_top = top + (QUIET_ZONE + y) as f32 * module;
                for (start, length) in run.code.runs(y) {
                    let x = left + (QUIET_ZONE + start) as f32 * module;
                    let rect = Bounds {
                        x,
                        y: row_top,
                        width: length as f32 * module,
                        height: module,
                    }
                    .rect();
                    dc.FillRectangle(&rect, &ink);
                }
            }
            dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        Ok(())
    }

    unsafe fn draw_ring(&self, dc: &ID2D1DeviceContext, ring: &RingRun) -> Result<()> {
        let center = Vector2 {
            X: ring.center_x,
            Y: ring.center_y,
        };
        let full = D2D1_ELLIPSE {
            point: center,
            radiusX: ring.radius,
            radiusY: ring.radius,
        };
        unsafe {
            // The track fades with the ring, so a ring on its way out leaves nothing.
            let [r, g, b] = ring.track_color.unwrap_or(super::tokens::RING_TRACK);
            let track = dc.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r,
                    g,
                    b,
                    a: ring.opacity,
                },
                None,
            )?;
            dc.DrawEllipse(&full, &track, ring.width, None);

            let [r, g, b] = super::tokens::PRIMARY;
            let white = dc.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r,
                    g,
                    b,
                    a: ring.opacity,
                },
                None,
            )?;
            if ring.fraction >= 0.999 {
                dc.DrawEllipse(&full, &white, ring.width, None);
                return Ok(());
            }
            if ring.fraction <= 0.0 {
                return Ok(());
            }
            let angle = ring.fraction * std::f32::consts::TAU;
            let top = Vector2 {
                X: center.X,
                Y: center.Y - ring.radius,
            };
            let end = Vector2 {
                X: center.X + ring.radius * angle.sin(),
                Y: center.Y - ring.radius * angle.cos(),
            };
            let factory = dc.GetFactory()?;
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(top, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: end,
                size: D2D_SIZE_F {
                    width: ring.radius,
                    height: ring.radius,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if ring.fraction > 0.5 {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            let round_ends = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                ..Default::default()
            };
            let stroke = factory.CreateStrokeStyle(&round_ends, None)?;
            dc.DrawGeometry(&path, &white, ring.width, &stroke);
        }
        Ok(())
    }

    unsafe fn draw_image(&self, dc: &ID2D1DeviceContext, image: &ImageRun) -> Result<()> {
        let bitmap = self.bitmap_for(dc, image)?;
        unsafe {
            let size = bitmap.GetSize();
            let brush = dc.CreateBitmapBrush(&bitmap, None, None)?;
            brush.SetTransform(&Matrix3x2::translation(
                image.x - (size.width - image.size) / 2.0,
                image.y - (size.height - image.size) / 2.0,
            ));
            let rect = Bounds {
                x: image.x,
                y: image.y,
                width: image.size,
                height: image.size,
            }
            .rect();
            let rounded = D2D1_ROUNDED_RECT {
                rect,
                radiusX: image.radius,
                radiusY: image.radius,
            };
            dc.FillRoundedRectangle(&rounded, &brush);
        }
        Ok(())
    }

    fn bitmap_for(&self, dc: &ID2D1DeviceContext, image: &ImageRun) -> Result<ID2D1Bitmap> {
        let size = image.size.ceil() as u32;
        let mut decoded = self.decoded.borrow_mut();
        if let Some(cached) = decoded.as_ref()
            && cached.size == size
            && Arc::ptr_eq(&cached.encoded, image.encoded)
        {
            return Ok(cached.bitmap.clone());
        }
        let bitmap = self.decode(dc, image.encoded, size)?;
        *decoded = Some(DecodedImage {
            encoded: image.encoded.clone(),
            size,
            bitmap: bitmap.clone(),
        });
        Ok(bitmap)
    }

    /// Scales down while decoding: a 640 px cover shown at 72 px would both
    /// waste memory and shimmer if the GPU-less device had to minify it.
    fn decode(&self, dc: &ID2D1DeviceContext, encoded: &[u8], size: u32) -> Result<ID2D1Bitmap> {
        unsafe {
            let stream = self.wic.CreateStream()?;
            stream.InitializeFromMemory(encoded)?;
            let decoder = self.wic.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )?;
            let frame = decoder.GetFrame(0)?;

            let (mut width, mut height) = (0, 0);
            frame.GetSize(&mut width, &mut height)?;
            let scale = size as f64 / width.min(height).max(1) as f64;
            let scaled_width = (width as f64 * scale).round().max(1.0) as u32;
            let scaled_height = (height as f64 * scale).round().max(1.0) as u32;

            let scaler = self.wic.CreateBitmapScaler()?;
            scaler.Initialize(
                &frame,
                scaled_width,
                scaled_height,
                WICBitmapInterpolationModeHighQualityCubic,
            )?;

            let converter = self.wic.CreateFormatConverter()?;
            converter.Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )?;
            dc.CreateBitmapFromWicBitmap(&converter, None)?.cast()
        }
    }

    fn format(&self, run: &TextRun) -> Result<IDWriteTextFormat> {
        let weight = if run.bold {
            DWRITE_FONT_WEIGHT_SEMI_BOLD
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        let family = match run.font {
            Font::Text => TEXT_FONT,
            Font::Icons => ICON_FONT,
        };
        let size = match run.font {
            Font::Text => run.size * self.text_scale.get(),
            Font::Icons => run.size,
        };
        // SAFETY: `self.dwrite` is a valid DirectWrite factory and static wide strings are NUL-terminated.
        unsafe {
            let format = self.dwrite.CreateTextFormat(
                family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                LOCALE,
            )?;
            format.SetTextAlignment(run.align.dwrite())?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let ellipsis = self.dwrite.CreateEllipsisTrimmingSign(&format)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            format.SetTrimming(&trimming, &ellipsis)?;
            Ok(format)
        }
    }
}

fn rgba([r, g, b, a]: [f32; 4]) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn vector([x, y]: Point) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn symbol_transform(symbol: Symbol, bounds: Bounds) -> Matrix3x2 {
    let scale = bounds.width.min(bounds.height) / 24.;
    let left = bounds.x + (bounds.width - 24. * scale) / 2.;
    let top = bounds.y + (bounds.height - 24. * scale) / 2.;
    let fit = Matrix3x2::scale(scale, scale) * Matrix3x2::translation(left, top);
    if symbol.mirrored() {
        Matrix3x2::scale(-1., 1.) * Matrix3x2::translation(24., 0.) * fit
    } else {
        fit
    }
}

fn symbol_stroke(factory: &ID2D1Factory) -> Result<ID2D1StrokeStyle> {
    let properties = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        ..Default::default()
    };
    // SAFETY: The style is solid, so it needs no dash array.
    unsafe { factory.CreateStrokeStyle(&properties, None) }
}

fn symbol_path(factory: &ID2D1Factory, part: &Part) -> Result<ID2D1PathGeometry> {
    let segments =
        icons::parse(part.path).map_err(|_| Error::new(E_INVALIDARG, "Invalid symbol path"))?;
    let (mode, begin) = match part.paint {
        Paint::Stroke(_) => (D2D1_FILL_MODE_WINDING, D2D1_FIGURE_BEGIN_HOLLOW),
        Paint::Winding => (D2D1_FILL_MODE_WINDING, D2D1_FIGURE_BEGIN_FILLED),
        Paint::EvenOdd => (D2D1_FILL_MODE_ALTERNATE, D2D1_FIGURE_BEGIN_FILLED),
    };
    // SAFETY: A move starts each figure. The sink is closed before the path is used.
    unsafe {
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        sink.SetFillMode(mode);
        let mut open = false;
        for segment in segments {
            match segment {
                Segment::Move(to) => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.BeginFigure(vector(to), begin);
                    open = true;
                }
                Segment::Line(to) => sink.AddLine(vector(to)),
                Segment::Cubic(a, b, to) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: vector(a),
                    point2: vector(b),
                    point3: vector(to),
                }),
                Segment::Arc {
                    to,
                    radii: [x, y],
                    rotation,
                    large,
                    clockwise,
                } => {
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: vector(to),
                        size: D2D_SIZE_F {
                            width: x,
                            height: y,
                        },
                        rotationAngle: rotation,
                        sweepDirection: if clockwise {
                            D2D1_SWEEP_DIRECTION_CLOCKWISE
                        } else {
                            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                        },
                        arcSize: if large {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        },
                    });
                }
                Segment::Close => {
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    open = false;
                }
            }
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        Ok(path)
    }
}

fn gradient_stops(
    dc: &ID2D1DeviceContext,
    stops: &[(f32, [f32; 4])],
) -> Result<ID2D1GradientStopCollection> {
    let stops: Vec<_> = stops
        .iter()
        .map(|&(position, color)| D2D1_GRADIENT_STOP {
            position,
            color: rgba(color),
        })
        .collect();
    // SAFETY: The stops are copied into a collection on this target.
    unsafe {
        ID2D1RenderTarget::CreateGradientStopCollection(
            dc,
            &stops,
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        )
    }
}

fn vertical_brush(
    dc: &ID2D1DeviceContext,
    top: f32,
    bottom: f32,
    stops: &[(f32, [f32; 4])],
) -> Result<ID2D1LinearGradientBrush> {
    let stops = gradient_stops(dc, stops)?;
    let gradient = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: vector([0., top]),
        endPoint: vector([0., bottom]),
    };
    // SAFETY: Brush and stops belong to this target.
    unsafe { dc.CreateLinearGradientBrush(&gradient, None, &stops) }
}

fn drop_level(level: Option<f32>) -> f32 {
    level
        .filter(|value| !value.is_nan())
        .unwrap_or(0.)
        .clamp(0., 1.)
}

fn relative_luminance(rgb: [f32; 3]) -> f32 {
    let [red, green, blue] = rgb.map(|channel| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

fn drop_accent(rgb: [u8; 3]) -> [f32; 3] {
    // White needs 3:1. Leave room for the rounding of the fill into eight bits.
    const LIMIT: f32 = 0.297;
    let rgb = rgb.map(|channel| f32::from(channel) / 255.);
    if relative_luminance(rgb) <= LIMIT {
        return rgb;
    }
    let (mut low, mut high) = (0., 1.);
    for _ in 0..10 {
        let middle = (low + high) * 0.5;
        if relative_luminance(rgb.map(|channel| channel * middle)) <= LIMIT {
            low = middle;
        } else {
            high = middle;
        }
    }
    rgb.map(|channel| channel * low)
}

fn draw_drop(dc: &ID2D1DeviceContext, run: &DropRun) -> Result<()> {
    let bounds = run.bounds;
    let short = bounds.width.min(bounds.height);
    if short <= 0. {
        return Ok(());
    }
    let rect = bounds.rect();
    let radius = run.radius.clamp(0., short / 2.);
    let shape = D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    };
    let white = |a| [1., 1., 1., a];
    let accent = run.accent.map(|rgb| {
        if run.bright {
            rgb.map(|channel| f32::from(channel) / 255.)
        } else {
            drop_accent(rgb)
        }
    });
    let body_accent = accent.filter(|_| run.level.is_none());
    let [r, g, b] = body_accent.unwrap_or(run.tint);
    let foot = |a| [r * 0.66, g * 0.66, b * 0.66, a];
    let main = matches!(run.kind, DropKind::Main);
    let lit = matches!(run.kind, DropKind::Lit);
    let body = if let Some([r, g, b]) = body_accent {
        let color = |light, alpha| [r * light, g * light, b * light, alpha];
        let (top, middle, bottom) = if main {
            (0.74, 0.85, 0.97)
        } else {
            (0.55, 0.62, 0.80)
        };
        [
            (0., color(0.73, top)),
            (0.45, color(0.85, middle)),
            (1., color(1., bottom)),
        ]
    } else if main {
        [(0., white(0.95)), (0.45, white(0.9)), (1., white(0.82))]
    } else {
        [
            (0., white(if lit { 0.4 } else { 0.16 })),
            (0.45, white(if lit { 0.34 } else { 0.05 })),
            (1., white(if lit { 0.38 } else { 0.1 })),
        ]
    };

    // SAFETY: All brushes and shapes are used on their creating target.
    unsafe {
        if !main || body_accent.is_some() {
            // Keep the white symbol legible even when the surface below is white.
            let veil =
                dc.CreateSolidColorBrush(&rgba([0., 0., 0., if lit { 0.38 } else { 0.24 }]), None)?;
            dc.FillRoundedRectangle(&shape, &veil);
        }
        dc.FillRoundedRectangle(&shape, &vertical_brush(dc, rect.top, rect.bottom, &body)?);
        if !main && body_accent.is_none() {
            let stops = gradient_stops(
                dc,
                &[
                    (0., foot(if lit { 0.75 } else { 0.57 })),
                    (0.56, foot(if lit { 0.36 } else { 0.09 })),
                    (1., foot(0.)),
                ],
            )?;
            let glow = dc.CreateRadialGradientBrush(
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: vector([
                        bounds.x + bounds.width / 2.,
                        rect.bottom + bounds.height * 0.15,
                    ]),
                    gradientOriginOffset: vector([0., 0.]),
                    radiusX: bounds.width * 0.72,
                    radiusY: bounds.height * 0.88,
                },
                None,
                &stops,
            )?;
            dc.FillRoundedRectangle(&shape, &glow);
        }

        let level = drop_level(run.level);
        if level > 0. {
            draw_drop_liquid(dc, run, &shape, level, accent)?;
        }

        let width = (0.75 * run.scale).clamp(0., short / 2.);
        if width > 0. {
            let inset = width / 2.;
            let rim = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rect.left + inset,
                    top: rect.top + inset,
                    right: rect.right - inset,
                    bottom: rect.bottom - inset,
                },
                radiusX: (radius - inset).max(0.),
                radiusY: (radius - inset).max(0.),
            };
            let brush = vertical_brush(
                dc,
                rect.top,
                rect.bottom,
                &[
                    (0., white(0.76)),
                    (0.24, white(0.28)),
                    (0.56, white(0.12)),
                    (1., [r, g, b, if main { 0.3 } else { 0.55 }]),
                ],
            )?;
            dc.DrawRoundedRectangle(&rim, &brush, width, None);
        }
    }
    Ok(())
}

fn draw_drop_liquid(
    dc: &ID2D1DeviceContext,
    run: &DropRun,
    shape: &D2D1_ROUNDED_RECT,
    level: f32,
    accent: Option<[f32; 3]>,
) -> Result<()> {
    let D2D_RECT_F {
        left,
        right,
        bottom,
        ..
    } = shape.rect;
    let y = bottom - run.bounds.height * level;
    let rise = liquid_rise(run.bounds, run.scale);
    let curve = D2D1_BEZIER_SEGMENT {
        point1: vector([left + run.bounds.width * 0.24, y - rise]),
        point2: vector([right - run.bounds.width * 0.24, y - rise]),
        point3: vector([right, y]),
    };
    let [r, g, b] = accent.unwrap_or(run.tint);
    let liquid = |light, a| [r * light, g * light, b * light, a];
    let (top_light, bottom_light) = if accent.is_some() {
        (1., 0.68)
    } else {
        (0.57, 0.41)
    };
    let fill = vertical_brush(
        dc,
        (y - rise).min(bottom - 0.01),
        bottom,
        &[
            (0., liquid(top_light, 0.86)),
            (1., liquid(bottom_light, 0.7)),
        ],
    )?;
    let width = (1.25 * run.scale).clamp(0., run.bounds.height / 2.);
    // SAFETY: Every geometry comes from this target's factory, and each sink is closed.
    unsafe {
        let factory = dc.GetFactory()?;
        let path = |body: bool| -> Result<ID2D1PathGeometry> {
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            if body {
                sink.BeginFigure(vector([left, y]), D2D1_FIGURE_BEGIN_FILLED);
                sink.AddBezier(&curve);
                sink.AddLine(vector([right, bottom]));
                sink.AddLine(vector([left, bottom]));
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            } else {
                sink.BeginFigure(vector([left, y]), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddBezier(&curve);
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close()?;
            Ok(path)
        };
        // Cut to the drop as shapes: a layer would cost the software device megabytes.
        let drop = factory.CreateRoundedRectangleGeometry(shape)?;
        let within = |geometry: &ID2D1PathGeometry| -> Result<ID2D1PathGeometry> {
            let cut = factory.CreatePathGeometry()?;
            let sink = cut.Open()?;
            geometry.CombineWithGeometry(
                &drop,
                D2D1_COMBINE_MODE_INTERSECT,
                None,
                D2D1_DEFAULT_FLATTENING_TOLERANCE,
                &sink,
            )?;
            sink.Close()?;
            Ok(cut)
        };
        dc.FillGeometry(&within(&path(true)?)?, &fill, None);
        if width > 0. {
            let line = factory.CreatePathGeometry()?;
            let sink = line.Open()?;
            path(false)?.Widen(width, None, None, D2D1_DEFAULT_FLATTENING_TOLERANCE, &sink)?;
            sink.Close()?;
            let highlight = if accent.is_some() {
                liquid(1., 0.95)
            } else {
                [1., 1., 1., 0.53]
            };
            let highlight = dc.CreateSolidColorBrush(&rgba(highlight), None)?;
            dc.FillGeometry(&within(&line)?, &highlight, None);
        }
    }
    Ok(())
}

#[cfg(test)]
mod drop_symbol_tests {
    use super::super::icons::ALL;
    use super::*;

    #[test]
    fn symbols_have_geometry_inside_the_view_box() -> Result<()> {
        unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let style = symbol_stroke(&factory.cast()?)?;
            for symbol in ALL {
                assert!(!symbol.parts().is_empty(), "{symbol:?}");
                for part in symbol.parts() {
                    let geometry = symbol_path(&factory.cast()?, part)?;
                    let bounds = match part.paint {
                        Paint::Stroke(width) => {
                            geometry.GetWidenedBounds(width, &style, None, 0.01)?
                        }
                        _ => geometry.GetBounds(None)?,
                    };
                    assert!(
                        bounds.left >= -0.3
                            && bounds.top >= -0.3
                            && bounds.right <= 24.3
                            && bounds.bottom <= 24.3
                            && bounds.right > bounds.left
                            && bounds.bottom > bounds.top,
                        "{symbol:?}: {bounds:?}"
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn previous_mirrors_next() {
        assert!(std::ptr::eq(Symbol::Previous.parts(), Symbol::Next.parts()));
        let bounds = Bounds {
            x: 10.,
            y: 20.,
            width: 80.,
            height: 48.,
        };
        let next = symbol_transform(Symbol::Next, bounds);
        let previous = symbol_transform(Symbol::Previous, bounds);
        assert_eq!(next.M11, -previous.M11);
        assert_eq!(next.M31 + 24. * next.M11, previous.M31);
        assert_eq!(next.M22, previous.M22);
        assert_eq!(next.M32, previous.M32);
        assert_eq!([next.M31, next.M32], [26., 20.]);
    }

    #[test]
    fn a_painter_draws_symbols_for_more_than_one_factory() -> Result<()> {
        // The thread of the test ends with it, and COM along with the thread.
        let painter = unsafe {
            use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            Painter {
                graphics: None,
                dwrite: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
                decoded: RefCell::default(),
                symbols: RefCell::default(),
                text_scale: Cell::new(1.),
            }
        };
        let painting = Painting {
            symbols: vec![SymbolRun {
                symbol: Symbol::Wifi,
                bounds: Bounds {
                    x: 0.,
                    y: 0.,
                    width: 24.,
                    height: 24.,
                },
                color: [1.; 4],
                dipped: None,
            }],
            ..Painting::default()
        };
        for _ in 0..3 {
            unsafe {
                let factory: ID2D1Factory1 =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                let bitmap = painter.wic.CreateBitmap(
                    24,
                    24,
                    &GUID_WICPixelFormat32bppPBGRA,
                    windows::Win32::Graphics::Imaging::WICBitmapCacheOnLoad,
                )?;
                let dc: ID2D1DeviceContext = factory
                    .CreateWicBitmapRenderTarget(&bitmap, &Default::default())?
                    .cast()?;
                dc.BeginDraw();
                painter.draw_on(&dc, &painting)?;
                dc.EndDraw(None, None)?;
            }
        }
        Ok(())
    }

    #[test]
    fn clamps_drop_levels() {
        for (value, expected) in [
            (None, 0.),
            (Some(f32::NAN), 0.),
            (Some(f32::NEG_INFINITY), 0.),
            (Some(-0.1), 0.),
            (Some(0.), 0.),
            (Some(0.25), 0.25),
            (Some(1.2), 1.),
            (Some(f32::INFINITY), 1.),
        ] {
            assert_eq!(drop_level(value), expected);
        }
    }

    const CELL: u32 = 64;
    const COLS: u32 = 11;
    const SHEET_WIDTH: u32 = CELL * COLS;
    const SHEET_HEIGHT: u32 = CELL * 10;

    fn paint_sheet(out: &str, background: [f32; 4]) -> Result<()> {
        let mut painting = Painting::default();
        for (row, (kind, level)) in [
            (DropKind::Clear, None),
            (DropKind::Lit, None),
            (DropKind::Main, None),
            (DropKind::Clear, Some(0.25)),
            (DropKind::Lit, Some(0.8)),
        ]
        .into_iter()
        .enumerate()
        {
            for (i, symbol) in ALL.into_iter().enumerate() {
                let x = (i as u32 % COLS * CELL + 6) as f32;
                let y = ((row as u32 * 2 + i as u32 / COLS) * CELL + 6) as f32;
                painting.drops.push(DropRun {
                    bounds: Bounds {
                        x,
                        y,
                        width: 52.,
                        height: 52.,
                    },
                    radius: 26.,
                    scale: 2.,
                    tint: if row == 0 || i % 2 == 0 {
                        [1.; 3]
                    } else {
                        [0.48, 0.64, 1.]
                    },
                    kind,
                    level,
                    accent: None,
                    bright: false,
                });
                painting.symbols.push(SymbolRun {
                    symbol,
                    bounds: Bounds {
                        x: x + 12.,
                        y: y + 12.,
                        width: 28.,
                        height: 28.,
                    },
                    color: if row == 2 {
                        [0.09, 0.075, 0.12, 1.]
                    } else {
                        [1.; 4]
                    },
                    dipped: None,
                });
            }
        }
        Painter::render_layers_to_png(
            SHEET_WIDTH,
            SHEET_HEIGHT,
            background,
            &[(&painting, 0., 0.)],
            out,
        )
    }

    #[test]
    fn renders_every_symbol_and_drop() {
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("islora-symbols-{}-{nonce}.png", std::process::id()));
        let out = path.to_str().unwrap();
        // The glass is never brighter than this behind white text.
        let ceiling = super::super::liquid::Look::default().ceiling;
        let result = paint_sheet(out, [ceiling, ceiling, ceiling, 1.])
            .and_then(|()| read_sheet_pixels(out, SHEET_WIDTH, SHEET_HEIGHT));
        let cleanup = std::fs::remove_file(path);
        let pixels = result.unwrap();
        cleanup.unwrap();

        let pixel = |x: u32, y: u32| {
            let offset = (4 * (y * SHEET_WIDTH + x)) as usize;
            &pixels[offset..offset + 3]
        };
        let linear = |c: u8| {
            let c = f32::from(c) / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        // WCAG contrast of a white symbol, against the 3:1 it asks for.
        let contrast = |bgr: &[u8]| {
            1.05 / (0.0722 * linear(bgr[0])
                + 0.7152 * linear(bgr[1])
                + 0.2126 * linear(bgr[2])
                + 0.05)
        };
        // On must stand out from off, not only by its dot or its label.
        let off = contrast(pixel(13, 32));
        let on = contrast(pixel(13, 2 * CELL + 32));
        assert!(off / on >= 1.8, "off {off}, on {on}");
        for row in 0..5 {
            for i in 0..ALL.len() as u32 {
                let x = i % COLS * CELL;
                let y = (row * 2 + i / COLS) * CELL;
                if row != 2 {
                    for (px, py) in [(13, 24), (13, 32), (13, 40), (50, 32)] {
                        let found = contrast(pixel(x + px, y + py));
                        assert!(found >= 3., "row {row}, {px} {py}: {found}");
                    }
                }
                let symbol_visible = (y + 18..y + 46).any(|py| {
                    (x + 18..x + 46).any(|px| {
                        pixel(px, py)
                            .iter()
                            .all(|&c| if row == 2 { c < 55 } else { c > 245 })
                    })
                });
                assert!(symbol_visible, "row {row}: {:?}", ALL[i as usize]);
            }
        }
    }

    #[test]
    fn vivid_drops_keep_white_icons_readable() {
        const TILE: u32 = 36;
        const ACROSS: u32 = 24;
        let mut accents = vec![
            [64, 156, 255],
            [182, 120, 255],
            [255, 204, 64],
            [255, 92, 86],
            [255, 159, 10],
        ];
        let grid = [0, 51, 102, 153, 204, 255];
        for r in grid {
            for g in grid {
                for b in grid {
                    accents.push([r, g, b]);
                }
            }
        }
        let mut painting = Painting::default();
        let styles = [
            (DropKind::Main, None),
            (DropKind::Lit, None),
            (DropKind::Clear, Some(0.25)),
            (DropKind::Clear, Some(0.6)),
            (DropKind::Clear, Some(1.0)),
        ];
        let origin = |i: usize| ((i as u32 % ACROSS) * TILE, (i as u32 / ACROSS) * TILE);
        for (i, (accent, (kind, level))) in accents
            .iter()
            .flat_map(|&accent| styles.map(|style| (accent, style)))
            .enumerate()
        {
            let (x, y) = origin(i);
            painting.drops.push(DropRun {
                bounds: Bounds {
                    x: (x + 2) as f32,
                    y: (y + 2) as f32,
                    width: 32.,
                    height: 32.,
                },
                radius: 16.,
                scale: 1.,
                tint: [1.; 3],
                kind,
                level,
                accent: Some(accent),
                bright: false,
            });
        }

        let width = TILE * ACROSS;
        let height = TILE * (painting.drops.len() as u32).div_ceil(ACROSS);
        let ceiling = super::super::liquid::Look::default().ceiling;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "islora-vivid-drops-{}-{nonce}.png",
            std::process::id()
        ));
        let out = path.to_str().unwrap();
        let written = Painter::render_layers_to_png(
            width,
            height,
            [ceiling, ceiling, ceiling, 1.],
            &[(&painting, 0., 0.)],
            out,
        )
        .and_then(|()| read_sheet_pixels(out, width, height));
        let cleanup = std::fs::remove_file(path);
        let pixels = written.unwrap();
        cleanup.unwrap();

        for (i, drop) in painting.drops.iter().enumerate() {
            let (x, y) = origin(i);
            // Measure the background across the whole space the icon can use.
            for dy in 9..27 {
                for dx in 9..27 {
                    let at = (4 * ((y + dy) * width + x + dx)) as usize;
                    let [b, g, r] = [pixels[at], pixels[at + 1], pixels[at + 2]];
                    let luminance = relative_luminance([r, g, b].map(|c| f32::from(c) / 255.));
                    let contrast = 1.05 / (luminance + 0.05);
                    assert!(
                        contrast >= 3.,
                        "{:?} {:?} {:?} at {dx},{dy}: {contrast}",
                        drop.accent,
                        drop.kind,
                        drop.level,
                    );
                }
            }
        }
    }

    #[test]
    fn a_dipped_icon_shows_in_bright_liquid_and_above_it() {
        const SIZE: u32 = 100;
        const DARK: [f32; 4] = [0.09, 0.075, 0.12, 1.];
        let ceiling = super::super::liquid::Look::default().ceiling;
        let whole = |size: f32| Bounds {
            x: (SIZE as f32 - size) / 2.,
            y: (SIZE as f32 - size) / 2.,
            width: size,
            height: size,
        };
        for level in [0.2, 0.5, 0.8, 1.] {
            let mut painting = Painting::default();
            painting.drops.push(DropRun {
                bounds: whole(100.),
                radius: 50.,
                scale: 2.,
                tint: [1.; 3],
                kind: DropKind::Clear,
                level: Some(level),
                accent: Some([255, 204, 64]),
                bright: true,
            });
            let path = std::env::temp_dir().join(format!(
                "islora-dipped-{}-{}.png",
                std::process::id(),
                (level * 10.) as u32
            ));
            let out = path.to_str().unwrap();
            let mut draw = |painting: &Painting| {
                let pixels = Painter::render_layers_to_png(
                    SIZE,
                    SIZE,
                    [ceiling, ceiling, ceiling, 1.],
                    &[(painting, 0., 0.)],
                    out,
                )
                .and_then(|()| read_sheet_pixels(out, SIZE, SIZE));
                std::fs::remove_file(&path).unwrap();
                pixels.unwrap()
            };
            let bare = draw(&painting);
            painting.symbols.push(SymbolRun {
                symbol: Symbol::Brightness,
                bounds: whole(50.),
                color: [1.; 4],
                dipped: Some((liquid_line(whole(100.), 2., level), DARK)),
            });
            let drawn = draw(&painting);
            let light = |pixels: &[u8], at: usize| {
                relative_luminance([2, 1, 0].map(|c| f32::from(pixels[at + c]) / 255.))
            };
            // The middle of the sun, all of it icon, but for the surface line itself.
            for y in 42..59 {
                let at = ((y * SIZE + 50) * 4) as usize;
                let (icon, below) = (light(&drawn, at), light(&bare, at));
                let contrast = (icon.max(below) + 0.05) / (icon.min(below) + 0.05);
                let line = liquid_line(whole(100.), 2., level);
                if (y as f32 - line).abs() > 4. {
                    assert!(contrast >= 3., "level {level}, row {y}: {contrast}");
                }
            }
        }
    }

    fn read_sheet_pixels(path: &str, width: u32, height: u32) -> Result<Vec<u8>> {
        use windows::Win32::Foundation::GENERIC_READ;
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        use windows::core::HSTRING;

        // SAFETY: The decoder and converter are dropped before uninitializing COM.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let result = (|| {
                let wic: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
                let decoder = wic.CreateDecoderFromFilename(
                    &HSTRING::from(path),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )?;
                let frame = decoder.GetFrame(0)?;
                let converter = wic.CreateFormatConverter()?;
                converter.Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.,
                    WICBitmapPaletteTypeMedianCut,
                )?;
                let mut pixels = vec![0; (width * height * 4) as usize];
                converter.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
                Ok(pixels)
            })();
            CoUninitialize();
            result
        }
    }

    #[test]
    #[ignore = "writes a preview to ISLORA_SYMBOL_SHEET"]
    fn symbol_sheet() -> Result<()> {
        let out = std::env::var("ISLORA_SYMBOL_SHEET").expect("set ISLORA_SYMBOL_SHEET");
        paint_sheet(&out, [0.39, 0.36, 0.45, 1.])
    }
}
