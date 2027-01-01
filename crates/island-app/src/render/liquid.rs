//! Liquid glass: what is behind the island, bent at its rim the way a lens
//! would. The compositor has no effect that bends and takes no shader, so a
//! thread of its own reads the screen (Desktop Duplication leaves this window
//! out, as it is excluded from capture) and draws the glass with Direct3D into a
//! swap chain that the compositor shows under the island's content.
//!
//! It works only while the island is on screen and something moves there or
//! behind it. When the screen cannot be read, the thread says so and ends, and
//! the renderer goes back to the plain glass.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureAccess,
    GraphicsCaptureAccessKind, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Security::Authorization::AppCapabilityAccess::AppCapabilityAccessStatus;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionStretch, Compositor};
use windows::Win32::Foundation::{
    COLORREF, CloseHandle, E_FAIL, HANDLE, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY,
    DXGI_MODE_ROTATION_UNSPECIFIED, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, SetEvent, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    WaitForSingleObject,
};
use windows::Win32::System::WinRT::Composition::{ICompositorDesktopInterop, ICompositorInterop};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowRect, LWA_ALPHA,
    PostMessageW, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowPos, ShowWindow,
    WDA_EXCLUDEFROMCAPTURE, WM_APP, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Error, Interface, PCSTR, PCWSTR, Result, factory, s, w};
use windows_numerics::Vector2;

use super::spring::{CALM, Spring, perceived, reduced_motion};

/// From the glass thread. The first value says which glass; the second is 0 when it
/// has ended because it could not go on, and `RESTING` when it has left the screen.
pub const MSG_LIQUID: u32 = WM_APP + 40;

const SHADER: &str = include_str!("liquid.hlsl");
pub const RESTING: isize = 1;
/// It can see the screen and starts on its way in. What stands on it may follow.
pub const ARRIVING: isize = 2;
const GLASS_CLASS: PCWSTR = w!("IsloraGlass");

// The way in and out: a drop swells out
// of the edge of the screen, its neck thins and breaks, it settles as a ball with a
// light inside, and spreads into the island. The way out is the same, faster.
/// Size of the ball, in DIPs.
const DROP: f32 = 50.0;
const DROP_TOP: f32 = 9.0;
const SPREAD_AFTER: Duration = Duration::from_millis(120);
const GATHER_FOR: Duration = Duration::from_millis(80);
/// After this the last of it is above the screen.
const REST_AFTER: Duration = Duration::from_millis(360);
/// The neck breaks once the drop is this far from the edge, in DIPs.
const NECK_BREAKS_AT: f32 = 7.0;
const NECK: f32 = 40.0;
/// How long the screen may stay unreadable, as during a change of resolution,
/// before the plain glass takes over.
const GIVE_UP_AFTER: Duration = Duration::from_secs(3);
/// The same before the first picture, when the island has nothing under its text.
const NO_START_AFTER: Duration = Duration::from_millis(400);
const REOPEN_EVERY: Duration = Duration::from_millis(200);
/// Behind a still island a video is followed at about 60 frames a second.
const STILL_FRAME: Duration = Duration::from_millis(15);
const FRAME_WAIT_MS: u32 = 16;
const NUDGE_EVERY: Duration = Duration::from_millis(25);
/// How long the graphics card may take to compare two pictures.
const ANSWER_WITHIN: Duration = Duration::from_millis(50);
const LIGHT_RISE: f32 = 26.0;
const LIGHT_FADE: f32 = 7.0;
const RIM_FADE: Duration = Duration::from_millis(300);

/// How far the glass of an open view reaches below its last line, in DIPs: clear
/// glass, where what is behind the island shows best.
const FOOT: f32 = 24.0;

// The default lens pulls 22 * .8 * 1.05 DIPs; frost taps reach 2 * 12 more.
const SAMPLE_MARGIN_DIP: f32 = 43.0;
// Linear taps and the texels that make up each mip reach two mip texels.
const MIP_MARGIN_TEXELS: f32 = 2.0;

struct ReadLimit {
    readable: Instant,
}

impl ReadLimit {
    fn new(now: Instant) -> Self {
        Self { readable: now }
    }

    fn read(&mut self, now: Instant, screen_has_frame: bool) {
        if screen_has_frame {
            self.readable = now;
        }
    }

    fn expired(&self, now: Instant, has_picture: bool) -> bool {
        now.duration_since(self.readable)
            >= if has_picture {
                GIVE_UP_AFTER
            } else {
                NO_START_AFTER
            }
    }

    /// Whether a screen that can be read is still of no use. One that merely stands
    /// still is, once there is a picture to go on with.
    fn gives_nothing(&self, now: Instant, has_picture: bool) -> bool {
        !has_picture && self.expired(now, false)
    }
}

/// What asking for a frame came to. An empty pool answers with an error that says
/// all is well, and only that one means there is no new frame.
fn frame_or_none<T>(asked: Result<T>) -> Result<Option<T>> {
    match asked {
        Ok(frame) => Ok(Some(frame)),
        Err(error) if error.code().is_ok() => Ok(None),
        Err(error) => Err(error),
    }
}

/// How the glass looks. Lengths are in DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub head: f32,
    pub ink: f32,
    pub ceiling: f32,
    pub foot: f32,
    pub frost: f32,
    pub lens: f32,
    pub bend: f32,
    pub split: f32,
    pub saturation: f32,
    pub shine: f32,
    pub shadow: f32,
    pub melt: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            head: 1.0,
            ink: 0.22,
            ceiling: 0.4,
            foot: 0.1,
            frost: 12.0,
            lens: 22.0,
            bend: 0.8,
            split: 0.012,
            saturation: 1.4,
            shine: 1.0,
            shadow: 1.0,
            melt: 6.0,
        }
    }
}

/// Where a rounded box is, in window pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rounded {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
}

enum Message {
    /// The pill springs to a place. Height, top and corners use the second spring.
    Pill(Rounded, Option<(Spring, Spring)>),
    /// The bubble springs to a place, starting over from the last one if given.
    Bubble(Rounded, Option<Spring>, Option<Rounded>),
    /// Comes out of the edge of the screen or goes back in, or, if told so, just is
    /// there or not.
    Shown(bool, bool),
    Rim(Option<[u8; 3]>, bool),
    Press,
    /// Something went well.
    Cheer,
}

#[derive(Default)]
struct Rim {
    at: [f32; 4],
    to: [f32; 4],
    fade: Option<(Instant, [f32; 4])>,
}

impl Rim {
    fn set(&mut self, color: Option<[u8; 3]>, instant: bool, now: Instant) {
        // Fade the strength when the color goes, without changing its hue.
        let to = color.map_or([0.0; 4], |[r, g, b]| {
            [
                f32::from(r) / 510.0,
                f32::from(g) / 510.0,
                f32::from(b) / 510.0,
                0.5,
            ]
        });
        if instant {
            self.to = to;
            self.finish();
        } else if self.to != to {
            self.step(now);
            self.to = to;
            self.fade = (self.at != to).then_some((now, self.at));
        }
    }

    fn finish(&mut self) {
        self.at = self.to;
        self.fade = None;
    }

    fn step(&mut self, now: Instant) -> bool {
        let Some((started, from)) = self.fade else {
            return false;
        };
        let elapsed = now.saturating_duration_since(started);
        if elapsed >= RIM_FADE {
            self.finish();
            return false;
        }
        let t = elapsed.as_secs_f32() / RIM_FADE.as_secs_f32();
        self.at = std::array::from_fn(|i| from[i] + (self.to[i] - from[i]) * t);
        true
    }

    fn light(&self) -> [f32; 4] {
        let [r, g, b, strength] = self.at;
        if strength > 0.0 {
            [r / strength, g / strength, b / strength, strength]
        } else {
            [0.0; 4]
        }
    }
}

/// One value on its way to another, moving just as the compositor moves it. The
/// steps are exact, so the frame rate makes no difference (Liquid Glass UI's
/// `stepSpring`, MIT).
#[derive(Clone, Copy, Debug, Default)]
struct Axis {
    at: f32,
    speed: f32,
    target: f32,
    rate: f32,
    damping: f32,
}

impl Axis {
    fn go(&mut self, target: f32, spring: Option<Spring>) {
        self.target = target;
        match spring {
            // The compositor's springs swing at one radian per period (measured).
            Some(spring) if !spring.period.is_zero() => {
                self.rate = 1.0 / spring.period.as_secs_f32();
                self.damping = spring.damping;
            }
            _ => {
                self.at = target;
                self.speed = 0.0;
            }
        }
    }

    /// For values from 0 to 1, which come to rest much closer to their goal than
    /// pixels need to.
    fn step_fine(&mut self, seconds: f32) -> bool {
        if self.at == self.target && self.speed == 0.0 {
            return false;
        }
        let (target, rate, damping) = (self.target * 200.0, self.rate, self.damping);
        let mut large = Self {
            at: self.at * 200.0,
            speed: self.speed * 200.0,
            target,
            rate,
            damping,
        };
        let moving = large.step(seconds);
        self.at = large.at / 200.0;
        self.speed = large.speed / 200.0;
        moving
    }

    /// Returns whether it is still moving.
    fn step(&mut self, seconds: f32) -> bool {
        if self.at == self.target && self.speed == 0.0 {
            return false;
        }
        let (away, rate) = (self.at - self.target, self.rate);
        if self.damping > 0.9995 {
            let b = self.speed + rate * away;
            let fall = (-rate * seconds).exp();
            self.at = self.target + (away + b * seconds) * fall;
            self.speed = (self.speed - rate * b * seconds) * fall;
        } else {
            let swing = rate * (1.0 - self.damping * self.damping).sqrt();
            let b = (self.speed + self.damping * rate * away) / swing;
            let fall = (-self.damping * rate * seconds).exp();
            let (sin, cos) = (swing * seconds).sin_cos();
            let left = (away * cos + b * sin) * fall;
            self.at = self.target + left;
            self.speed = fall * swing * (b * cos - away * sin) - self.damping * rate * left;
        }
        if (self.at - self.target).abs() < 0.05 && self.speed.abs() < 1.0 {
            self.at = self.target;
            self.speed = 0.0;
        }
        true
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Moving {
    left: Axis,
    top: Axis,
    width: Axis,
    height: Axis,
    radius: Axis,
}

impl Moving {
    fn go(&mut self, to: Rounded, across: Option<Spring>, down: Option<Spring>) {
        self.left.go(to.left, across);
        self.width.go(to.width, across);
        self.top.go(to.top, down);
        self.height.go(to.height, down);
        self.radius.go(to.radius, down);
    }

    fn step(&mut self, seconds: f32) -> bool {
        let axes = [
            &mut self.left,
            &mut self.top,
            &mut self.width,
            &mut self.height,
            &mut self.radius,
        ];
        axes.into_iter()
            .fold(false, |moving, axis| axis.step(seconds) | moving)
    }

    fn now(&self) -> Rounded {
        Rounded {
            left: self.left.at,
            top: self.top.at,
            width: self.width.at.max(0.0),
            height: self.height.at.max(0.0),
            radius: self.radius.at.max(0.0),
        }
    }
}

/// Where the pill is on its way in or out.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// It is where the island wants it.
    Set,
    /// A drop, coming out of the edge of the screen.
    Falling,
    /// Drawing together into a drop, then going up.
    Leaving { up: bool },
}

/// The ball the island starts and ends as.
fn drop_at(middle: f32, top: f32, scale: f32) -> Rounded {
    let size = DROP * scale;
    Rounded {
        left: middle - size / 2.0,
        top,
        width: size,
        height: size,
        radius: size / 2.0,
    }
}

/// A body of glass that moves fast is drawn out along its way, and thinner across.
fn drawn_out(shape: Rounded, stretch: f32) -> Rounded {
    let height = shape.height * (1.0 + stretch);
    let width = shape.width * (1.0 - 0.55 * stretch);
    Rounded {
        left: shape.left + (shape.width - width) / 2.0,
        top: shape.top + (shape.height - height) / 2.0,
        width,
        height,
        radius: shape.radius,
    }
}

/// How large the curves of a notch are for `pill`: whole while its straight sides
/// run into the edge of the screen, and gone once they begin the curves' size below
/// it. A ball has no such sides, wherever it is.
fn curves(pill: Rounded, whole: f32) -> f32 {
    if whole <= 0.0 {
        return 0.0;
    }
    let below = (pill.top + pill.radius) / whole;
    // A press moves the notch a little, which must not show in its curves.
    let reach = ((1.0 - below) / 0.65).clamp(0.0, 1.0);
    let sides = (pill.top + pill.height - pill.radius) / whole;
    whole * reach * (sides - 1.0).clamp(0.0, 1.0)
}

/// What the shader is told. The layout is that of `Glass` in liquid.hlsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Constants {
    pill: [f32; 4],
    bubble: [f32; 4],
    size: [f32; 2],
    pill_radius: f32,
    bubble_radius: f32,
    dip: f32,
    melt: f32,
    shoulder: f32,
    frost: f32,
    lens: f32,
    bend: f32,
    split: f32,
    saturation: f32,
    head: f32,
    ink: f32,
    foot: f32,
    shine: f32,
    light: [f32; 4],
    area: [f32; 4],
    neck: f32,
    shadow: f32,
    fog: f32,
    ceiling: f32,
    rim: [f32; 4],
}

const _: () = assert!(size_of::<Constants>().is_multiple_of(16));

/// Everything about one picture of the glass but the look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Pose {
    pill: Rounded,
    bubble: Rounded,
    /// Size of a notch's curves in pixels, 0 for a floating island.
    shoulder: f32,
    scale: f32,
    light: [f32; 4],
    area: [f32; 4],
    neck: f32,
    fog: f32,
    rim: [f32; 4],
}

fn constants(pose: &Pose, look: &Look, size: (u32, u32)) -> Constants {
    let centred = |shape: Rounded| {
        [
            shape.left + shape.width / 2.0,
            shape.top + shape.height / 2.0,
            shape.width / 2.0,
            shape.height / 2.0,
        ]
    };
    let round = |shape: Rounded| shape.radius.min(shape.width.min(shape.height) / 2.0);
    Constants {
        pill: centred(pose.pill),
        bubble: centred(pose.bubble),
        size: [size.0 as f32, size.1 as f32],
        pill_radius: round(pose.pill),
        bubble_radius: round(pose.bubble),
        dip: pose.scale,
        melt: look.melt * pose.scale,
        shoulder: pose.shoulder,
        frost: look.frost * pose.scale,
        lens: look.lens * pose.scale,
        bend: look.bend,
        split: look.split,
        saturation: look.saturation,
        head: look.head,
        ink: look.ink,
        foot: look.foot,
        shine: look.shine,
        light: pose.light,
        area: pose.area,
        neck: pose.neck,
        shadow: look.shadow,
        fog: pose.fog,
        ceiling: look.ceiling,
        rim: pose.rim,
    }
}

/// An open view stands on a foot of clear glass; a pill has none.
fn with_foot(shape: Rounded, scale: f32) -> Rounded {
    let open = ((shape.height / scale - 80.0) / 60.0).clamp(0.0, 1.0);
    Rounded {
        height: shape.height + FOOT * scale * open * open * (3.0 - 2.0 * open),
        ..shape
    }
}

fn full_rect(size: (u32, u32)) -> RECT {
    RECT {
        right: size.0 as i32,
        bottom: size.1 as i32,
        ..Default::default()
    }
}

/// The glass as it stands, and all the picture its shader can reach.
fn news_bounds(pose: &Pose, size: (u32, u32)) -> RECT {
    // The foot is already in pose.pill, as are the stretches of the drop.
    let pill = pose.pill;
    let (mut left, mut top, mut right, mut bottom) = (
        pill.left,
        pill.top,
        pill.left + pill.width,
        pill.top + pill.height,
    );
    if pose.shoulder > 0.0 {
        left -= pose.shoulder;
        right += pose.shoulder;
        top = top.min(-pose.shoulder);
        bottom = bottom.max(pose.shoulder);
    }
    let bubble = pose.bubble;
    if bubble.width.min(bubble.height) > 1.0 {
        left = left.min(bubble.left);
        top = top.min(bubble.top);
        right = right.max(bubble.left + bubble.width);
        bottom = bottom.max(bubble.top + bubble.height);
    }
    // The smooth union reaches at most a quarter of its bridge beyond either box.
    let bridge = 6.0 * pose.scale / 4.0;
    // The neck joins the plane above the screen, up to its full melt distance.
    let neck = if pose.neck > 0.5 {
        top = top.min(0.0);
        pose.neck
    } else {
        0.0
    };
    let mip_margin = |level: u32| {
        let level = level.min(u32::BITS - 1);
        let texel = |length: u32| length as f32 / (length >> level).max(1) as f32;
        MIP_MARGIN_TEXELS * texel(size.0).max(texel(size.1))
    };
    // Frost samples at log2(sigma) - .2, brightness at levels 3 and 5.
    let frost_mip = ((12.0 * pose.scale).log2() - 0.2).max(0.0).ceil() as u32;
    let samples = (SAMPLE_MARGIN_DIP * pose.scale + mip_margin(frost_mip)).max(mip_margin(5));
    let margin = bridge + neck + 0.7 + samples;
    let edge = |at: f32, length: u32| (at as i32).clamp(0, length as i32);
    RECT {
        left: edge((left - margin).floor(), size.0),
        top: edge((top - margin).floor(), size.1),
        right: edge((right + margin).ceil(), size.0),
        bottom: edge((bottom + margin).ceil(), size.1),
    }
}

fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    unsafe {
        let (mut code, mut errors): (Option<ID3DBlob>, Option<ID3DBlob>) = (None, None);
        let made = D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            s!("liquid.hlsl"),
            None,
            None,
            entry,
            target,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        );
        let bytes = |blob: &ID3DBlob| {
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
                .to_vec()
        };
        if let Err(error) = made {
            if let Some(errors) = &errors {
                eprintln!("liquid shader: {}", String::from_utf8_lossy(&bytes(errors)));
            }
            return Err(error);
        }
        code.as_ref().map(bytes).ok_or_else(Error::empty)
    }
}

struct Shaders {
    vertex: Vec<u8>,
    glass: Vec<u8>,
    changed: Vec<u8>,
}

/// Compiled once for as long as the app runs.
fn shaders() -> Result<&'static Shaders> {
    static SHADERS: OnceLock<Shaders> = OnceLock::new();
    if let Some(shaders) = SHADERS.get() {
        return Ok(shaders);
    }
    let made = Shaders {
        vertex: compile(s!("vs_main"), s!("vs_5_0"))?,
        glass: compile(s!("ps_main"), s!("ps_5_0"))?,
        changed: compile(s!("ps_changed"), s!("ps_5_0"))?,
    };
    Ok(SHADERS.get_or_init(|| made))
}

/// Draws the glass over a picture of what is behind the window.
struct Drawing {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    vertex: ID3D11VertexShader,
    glass: ID3D11PixelShader,
    changed: ID3D11PixelShader,
    constants: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    query: ID3D11Query,
    /// The picture, and the one the glass was last drawn over.
    back: ID3D11Texture2D,
    back_view: ID3D11ShaderResourceView,
    before: ID3D11Texture2D,
    before_view: ID3D11ShaderResourceView,
    size: (u32, u32),
}

impl Drawing {
    fn new(device: &ID3D11Device, context: &ID3D11DeviceContext, size: (u32, u32)) -> Result<Self> {
        let code = shaders()?;
        unsafe {
            let (mut vertex, mut glass, mut changed) = (None, None, None);
            device.CreateVertexShader(&code.vertex, None, Some(&mut vertex))?;
            device.CreatePixelShader(&code.glass, None, Some(&mut glass))?;
            device.CreatePixelShader(&code.changed, None, Some(&mut changed))?;
            let mut constants = None;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<Constants>() as u32,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut constants),
            )?;
            let mut sampler = None;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxLOD: f32::MAX,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            let mut query = None;
            device.CreateQuery(
                &D3D11_QUERY_DESC {
                    Query: D3D11_QUERY_OCCLUSION_PREDICATE,
                    MiscFlags: 0,
                },
                Some(&mut query),
            )?;
            let picture = |levels: u32| -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
                let mips = levels != 1;
                let target = if mips { D3D11_BIND_RENDER_TARGET.0 } else { 0 };
                let flags = if mips {
                    D3D11_RESOURCE_MISC_GENERATE_MIPS.0
                } else {
                    0
                };
                let mut texture = None;
                device.CreateTexture2D(
                    &D3D11_TEXTURE2D_DESC {
                        Width: size.0,
                        Height: size.1,
                        MipLevels: levels,
                        ArraySize: 1,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        Usage: D3D11_USAGE_DEFAULT,
                        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | target) as u32,
                        MiscFlags: flags as u32,
                        ..Default::default()
                    },
                    None,
                    Some(&mut texture),
                )?;
                let texture = texture.ok_or_else(Error::empty)?;
                let mut view = None;
                device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
                Ok((texture, view.ok_or_else(Error::empty)?))
            };
            let (back, back_view) = picture(0)?;
            let (before, before_view) = picture(1)?;
            Ok(Self {
                device: device.clone(),
                context: context.clone(),
                vertex: vertex.ok_or_else(Error::empty)?,
                glass: glass.ok_or_else(Error::empty)?,
                changed: changed.ok_or_else(Error::empty)?,
                constants: constants.ok_or_else(Error::empty)?,
                sampler: sampler.ok_or_else(Error::empty)?,
                query: query.ok_or_else(Error::empty)?,
                back,
                back_view,
                before,
                before_view,
                size,
            })
        }
    }

    fn pass(&self, shader: &ID3D11PixelShader, target: Option<ID3D11RenderTargetView>, area: RECT) {
        unsafe {
            let context = &self.context;
            context.OMSetRenderTargets(Some(&[target]), None);
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: area.left as f32,
                TopLeftY: area.top as f32,
                Width: (area.right - area.left) as f32,
                Height: (area.bottom - area.top) as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(&self.vertex, None);
            context.PSSetShader(shader, None);
            context.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            context.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            context.PSSetShaderResources(
                0,
                Some(&[Some(self.back_view.clone()), Some(self.before_view.clone())]),
            );
            context.Draw(3, 0);
            context.PSSetShaderResources(0, Some(&[None, None]));
        }
    }

    /// Whether the picture differs from the one the glass was last drawn over.
    /// The island's own frames reach the screen too, and count as news there: if
    /// they made the glass draw again, it would never come to rest.
    fn has_changed(&self, area: RECT) -> Result<bool> {
        self.has_changed_within(area, ANSWER_WITHIN)
    }

    /// With no answer after `patience` it counts as changed.
    fn has_changed_within(&self, area: RECT, patience: Duration) -> Result<bool> {
        if area.left >= area.right || area.top >= area.bottom {
            return Ok(false);
        }
        unsafe {
            self.context.Begin(&self.query);
            self.pass(&self.changed, None, area);
            self.context.End(&self.query);
            self.context.Flush();
            let start = Instant::now();
            loop {
                if let Some(changed) = self.answer() {
                    return Ok(changed);
                }
                if start.elapsed() > patience {
                    return Ok(true);
                }
                std::thread::sleep(Duration::from_micros(200));
            }
        }
    }

    /// What the query found, once it is in. `GetData` returns S_FALSE until then,
    /// which the binding hides, so it is called by hand: asked twice, the answer
    /// could come in between and be taken for a no.
    fn answer(&self) -> Option<bool> {
        let mut passed = windows::core::BOOL(0);
        let code = unsafe {
            (Interface::vtable(&self.context).GetData)(
                Interface::as_raw(&self.context),
                Interface::as_raw(&self.query),
                (&raw mut passed).cast(),
                size_of_val(&passed) as u32,
                0,
            )
        };
        match code.0 {
            0 => Some(passed.as_bool()),
            1 => None,
            // With the device lost, the next draw finds that out.
            _ => Some(true),
        }
    }

    /// Call after a new picture was put into `back` and before the glass is drawn.
    fn take_picture(&self) {
        unsafe {
            self.context
                .CopySubresourceRegion(&self.before, 0, 0, 0, 0, &self.back, 0, None);
            self.context.GenerateMips(&self.back_view);
        }
    }

    // Even a still screen may have changed outside the last small glass.
    fn refresh_picture(&self, news: bool, drawn: Option<RECT>, area: RECT) {
        if news || drawn != Some(area) {
            self.take_picture();
        }
    }

    fn target(&self, texture: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
        let mut view = None;
        unsafe {
            self.device
                .CreateRenderTargetView(texture, None, Some(&mut view))?
        };
        view.ok_or_else(Error::empty)
    }

    fn draw(&self, texture: &ID3D11Texture2D, constants: &Constants) -> Result<()> {
        let target = self.target(texture)?;
        unsafe {
            self.context.UpdateSubresource(
                &self.constants,
                0,
                None,
                std::ptr::from_ref(constants).cast(),
                0,
                0,
            );
        }
        self.pass(&self.glass, Some(target), full_rect(self.size));
        Ok(())
    }

    fn clear(&self, texture: &ID3D11Texture2D) -> Result<()> {
        let target = self.target(texture)?;
        unsafe { self.context.ClearRenderTargetView(&target, &[0.0; 4]) };
        Ok(())
    }
}

/// The display `monitor` is, with the adapter it is connected to. On a laptop with
/// two graphics chips the screen can only be read through that one.
fn output_of(monitor: HMONITOR) -> Result<(IDXGIAdapter1, IDXGIOutput)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut index = 0;
        while let Ok(adapter) = factory.EnumAdapters1(index) {
            index += 1;
            let mut number = 0;
            while let Ok(output) = adapter.EnumOutputs(number) {
                number += 1;
                if output.GetDesc()?.Monitor == monitor {
                    return Ok((adapter, output));
                }
            }
        }
        Err(Error::new(E_FAIL, "no adapter shows this monitor"))
    }
}

/// The graphics chip Windows would use to save power.
fn saving_adapter() -> Result<IDXGIAdapter1> {
    unsafe {
        let factory: IDXGIFactory6 = CreateDXGIFactory1()?;
        factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER)
    }
}

fn device_on(adapter: &IDXGIAdapter1) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut context) = (None, None);
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            // Drivers would use threads of their own for a picture this small.
            D3D11_CREATE_DEVICE_BGRA_SUPPORT
                | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }
    Ok((
        device.ok_or_else(Error::empty)?,
        context.ok_or_else(Error::empty)?,
    ))
}

fn touches(rect: &RECT, area: &RECT) -> bool {
    rect.left < area.right
        && rect.right > area.left
        && rect.top < area.bottom
        && rect.bottom > area.top
}

/// The part of the window that is on the monitor, in the monitor's coordinates,
/// and where it starts in the window.
fn visible_part(window: &RECT, monitor: &RECT, size: (u32, u32)) -> Option<(RECT, POINT)> {
    let (left, top) = (window.left - monitor.left, window.top - monitor.top);
    let part = RECT {
        left: left.max(0),
        top: top.max(0),
        right: (left + size.0 as i32).min(monitor.right - monitor.left),
        bottom: (top + size.1 as i32).min(monitor.bottom - monitor.top),
    };
    (part.left < part.right && part.top < part.bottom).then_some((
        part,
        POINT {
            x: part.left - left,
            y: part.top - top,
        },
    ))
}

/// Whether Windows lets this app read the screen without a yellow frame round it.
/// It answers without asking the user anything.
fn may_capture_unframed() -> bool {
    static ALLOWED: OnceLock<bool> = OnceLock::new();
    *ALLOWED.get_or_init(|| {
        GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)
            .and_then(|asked| asked.join())
            .is_ok_and(|answer| answer == AppCapabilityAccessStatus::Allowed)
    })
}

/// An event shared with the handler that sets it, which may still be running when
/// the capture is dropped.
struct Signal(HANDLE);

// An event handle may be used from any thread.
unsafe impl Send for Signal {}
unsafe impl Sync for Signal {}

impl Drop for Signal {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// The screen through Windows Graphics Capture. It costs a little more than Desktop
/// Duplication and does not say what changed, but it works whichever graphics chip
/// the screen hangs on.
struct Capture {
    item: GraphicsCaptureItem,
    closed_token: i64,
    closed: Arc<AtomicBool>,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    arrived: Arc<Signal>,
}

impl Capture {
    fn open(monitor: HMONITOR, device: &ID3D11Device) -> Result<Self> {
        if !may_capture_unframed() {
            return Err(Error::new(E_FAIL, "the screen could only be read framed"));
        }
        unsafe {
            let device: IDirect3DDevice =
                CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
            let item: GraphicsCaptureItem =
                factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?
                    .CreateForMonitor(monitor)?;
            let size = item.Size()?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
                &device,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                size,
            )?;
            let session = pool.CreateCaptureSession(&item)?;
            let arrived = Arc::new(Signal(CreateEventW(None, false, false, None)?));
            let closed = Arc::new(AtomicBool::new(false));
            let signal = Arc::clone(&arrived);
            let lost = Arc::clone(&closed);
            let closed_token = item.Closed(&TypedEventHandler::new(move |_, _| {
                lost.store(true, Ordering::Release);
                let _ = SetEvent(signal.0);
                Ok(())
            }))?;
            let capture = Self {
                item,
                closed_token,
                closed,
                pool,
                session,
                size,
                arrived,
            };
            capture.session.SetIsBorderRequired(false)?;
            let _ = capture.session.SetIsCursorCaptureEnabled(false);
            let arrived = Arc::clone(&capture.arrived);
            capture
                .pool
                .FrameArrived(&TypedEventHandler::new(move |_, _| {
                    let _ = SetEvent(arrived.0);
                    Ok(())
                }))?;
            capture.session.StartCapture()?;
            Ok(capture)
        }
    }

    fn try_frame(&self) -> Result<Option<Direct3D11CaptureFrame>> {
        if self.closed.load(Ordering::Acquire) {
            return Err(DXGI_ERROR_ACCESS_LOST.into());
        }
        frame_or_none(self.pool.TryGetNextFrame())
    }

    /// Hands the newest frame to `copy`, if one comes in time.
    fn next(
        &self,
        wait_ms: u32,
        copy: impl FnOnce(&ID3D11Texture2D) -> Result<bool>,
    ) -> Result<bool> {
        let mut newest = self.try_frame()?;
        if newest.is_none() {
            unsafe { WaitForSingleObject(self.arrived.0, wait_ms) };
            newest = self.try_frame()?;
        }
        // Drain at most the pool's two slots, even if frames keep arriving.
        for _ in 0..2 {
            let Some(newer) = self.try_frame()? else {
                break;
            };
            if let Some(older) = newest.replace(newer) {
                older.Close()?;
            }
        }
        let Some(frame) = newest else {
            return Ok(false);
        };
        let copied = (|| {
            if frame.ContentSize()? != self.size {
                return Err(DXGI_ERROR_ACCESS_LOST.into());
            }
            let texture: ID3D11Texture2D = unsafe {
                frame
                    .Surface()?
                    .cast::<IDirect3DDxgiInterfaceAccess>()?
                    .GetInterface()?
            };
            copy(&texture)
        })();
        frame.Close()?;
        copied
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.item.RemoveClosed(self.closed_token);
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

enum Source {
    Duplication(IDXGIOutputDuplication),
    Capture(Capture),
}

fn duplicate(output: &IDXGIOutput, device: &ID3D11Device) -> Result<IDXGIOutputDuplication> {
    unsafe {
        // Asking for this format has Windows convert an HDR desktop.
        match output.cast::<IDXGIOutput5>() {
            Ok(output) => output.DuplicateOutput1(device, 0, &[DXGI_FORMAT_B8G8R8A8_UNORM]),
            Err(_) => output.cast::<IDXGIOutput1>()?.DuplicateOutput(device),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum FrameNews {
    None,
    Away,
    Glass,
}

impl FrameNews {
    fn of(rect: &RECT, glass: &RECT, window: &RECT) -> Self {
        if !touches(rect, window) {
            Self::None
        } else if touches(rect, glass) {
            Self::Glass
        } else {
            Self::Away
        }
    }
}

/// A look at the screen.
struct Screen {
    source: Source,
    window: RECT,
    part: RECT,
    at: POINT,
    /// The first picture is the whole screen, whatever it says has changed.
    first: bool,
    metadata: Vec<u8>,
}

impl Screen {
    fn open(hwnd: HWND, device: &ID3D11Device, size: (u32, u32)) -> Result<Self> {
        // For a look at what happens where the screen cannot be read.
        if std::env::args().any(|arg| arg == "--liquid-blind") {
            return Err(Error::new(E_FAIL, "asked not to look"));
        }
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut about = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(monitor, &mut about).ok()?;
            let mut window = RECT::default();
            GetWindowRect(hwnd, &mut window)?;
            let (part, at) = visible_part(&window, &about.rcMonitor, size)
                .ok_or_else(|| Error::new(E_FAIL, "the island is off the screen"))?;
            // Duplication shows a turned screen lying on its side.
            let upright = |output: &IDXGIOutput| {
                output.GetDesc().is_ok_and(|about| {
                    matches!(
                        about.Rotation,
                        DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_UNSPECIFIED
                    )
                })
            };
            let duplication = output_of(monitor)
                .ok()
                .filter(|(_, output)| upright(output))
                .and_then(|(_, output)| duplicate(&output, device).ok());
            let source = match duplication {
                Some(duplication) => Source::Duplication(duplication),
                None => Source::Capture(Capture::open(monitor, device)?),
            };
            Ok(Self {
                source,
                window,
                part,
                at,
                first: true,
                metadata: Vec::new(),
            })
        }
    }

    /// Takes the next frame of the screen, if one comes in time. Returns whether
    /// it has news for the glass.
    fn read(&mut self, drawing: &Drawing, area: RECT, wait_ms: u32) -> Result<bool> {
        let copied = match &self.source {
            Source::Capture(capture) => {
                if capture.next(wait_ms, |texture| {
                    self.copy(drawing, texture);
                    Ok(true)
                })? {
                    FrameNews::Glass
                } else {
                    FrameNews::None
                }
            }
            Source::Duplication(duplication) => {
                let duplication = duplication.clone();
                self.read_duplicated(&duplication, drawing, area, wait_ms)?
            }
        };
        unsafe { drawing.device.GetDeviceRemovedReason()? };
        if copied != FrameNews::Glass {
            return Ok(false);
        }
        let first = std::mem::replace(&mut self.first, false);
        Ok(first || drawing.has_changed(area)?)
    }

    /// Puts what is behind the window into the picture.
    fn copy(&self, drawing: &Drawing, texture: &ID3D11Texture2D) {
        let from = D3D11_BOX {
            left: self.part.left as u32,
            top: self.part.top as u32,
            front: 0,
            right: self.part.right as u32,
            bottom: self.part.bottom as u32,
            back: 1,
        };
        unsafe {
            drawing.context.CopySubresourceRegion(
                &drawing.back,
                0,
                self.at.x as u32,
                self.at.y as u32,
                0,
                texture,
                0,
                Some(&from),
            );
        }
    }

    fn read_duplicated(
        &mut self,
        duplication: &IDXGIOutputDuplication,
        drawing: &Drawing,
        area: RECT,
        wait_ms: u32,
    ) -> Result<FrameNews> {
        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut frame = None;
            match duplication.AcquireNextFrame(wait_ms, &mut info, &mut frame) {
                Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                    return Ok(FrameNews::None);
                }
                other => other?,
            }
            let copied = (|| -> Result<FrameNews> {
                // Without a present time there is no new picture. The very first
                // frame is often such a one, and black.
                if info.LastPresentTime == 0 {
                    return Ok(FrameNews::None);
                }
                let news = if self.first {
                    FrameNews::Glass
                } else {
                    self.is_news(duplication, &info, area)
                };
                if news != FrameNews::None {
                    // Keep the whole latest window, even what the glass cannot see yet.
                    let texture: ID3D11Texture2D = frame.ok_or_else(Error::empty)?.cast()?;
                    self.copy(drawing, &texture);
                }
                Ok(news)
            })();
            duplication.ReleaseFrame()?;
            copied
        }
    }

    /// Whether anything changed behind the glass or the rest of the window.
    fn is_news(
        &mut self,
        duplication: &IDXGIOutputDuplication,
        info: &DXGI_OUTDUPL_FRAME_INFO,
        area: RECT,
    ) -> FrameNews {
        let size = info.TotalMetadataBufferSize as usize;
        if size == 0 {
            return FrameNews::Glass;
        }
        if self.metadata.len() < size {
            self.metadata.resize(size, 0);
        }
        let (x, y) = (self.part.left - self.at.x, self.part.top - self.at.y);
        let glass = RECT {
            left: area.left + x,
            top: area.top + y,
            right: area.right + x,
            bottom: area.bottom + y,
        };
        let news = |rect: &RECT| FrameNews::of(rect, &glass, &self.part);
        unsafe {
            let mut used = 0;
            let buffer = self.metadata.as_mut_ptr();
            let length = self.metadata.len() as u32;
            if duplication
                .GetFrameMoveRects(length, buffer.cast(), &mut used)
                .is_err()
            {
                return FrameNews::Glass;
            }
            let mut result = FrameNews::None;
            for index in 0..used as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>() {
                let moved = buffer
                    .cast::<DXGI_OUTDUPL_MOVE_RECT>()
                    .add(index)
                    .read_unaligned();
                let dest = moved.DestinationRect;
                let source = RECT {
                    left: moved.SourcePoint.x,
                    top: moved.SourcePoint.y,
                    right: moved.SourcePoint.x + dest.right - dest.left,
                    bottom: moved.SourcePoint.y + dest.bottom - dest.top,
                };
                result = result.max(news(&dest)).max(news(&source));
            }
            if duplication
                .GetFrameDirtyRects(length, buffer.cast(), &mut used)
                .is_err()
            {
                return FrameNews::Glass;
            }
            (0..used as usize / size_of::<RECT>())
                .map(|index| buffer.cast::<RECT>().add(index).read_unaligned())
                .fold(result, |result, rect| result.max(news(&rect)))
        }
    }
}

/// A look at the screen on its way from the thread that started it. One thread at a
/// time has it, and what it holds may be used from any.
struct Opened(Result<Screen>);

unsafe impl Send for Opened {}

/// The thread's side of the glass.
struct Worker {
    /// The window of the glass, and that of the island, which hears from it.
    hwnd: isize,
    island: isize,
    id: usize,
    messages: Receiver<Message>,
    drawing: Drawing,
    swap_chain: IDXGISwapChain1,
    screen: Option<Screen>,
    opening: Option<Receiver<Opened>>,
    /// When the screen was last readable, and when to try again.
    read_limit: ReadLimit,
    retry_at: Instant,
    screen_error: Option<Error>,
    /// Tests look at the screen, where this window then shows up behind itself.
    /// They keep the picture taken before the island first appeared.
    frozen: bool,
    /// Whether there ever was a picture.
    worked: Arc<AtomicBool>,
    has_picture: bool,
    pill: Moving,
    bubble: Moving,
    /// Where the island wants the pill, and a bubble that waits for it to get there.
    goal: Rounded,
    waiting_bubble: Option<(Rounded, Option<Spring>, Option<Rounded>)>,
    stage: Stage,
    neck: Axis,
    /// 1 while nothing is known of what lies behind: the glass is black, and clears
    /// once there is a picture.
    fog: Axis,
    /// The wobble of a press.
    gel: Axis,
    /// The island still has to hear that the glass is on its way in.
    announce: bool,
    plain: bool,
    shown: bool,
    since: Instant,
    light: f32,
    light_target: f32,
    light_at: Option<(f32, f32)>,
    rim: Rim,
    look: Look,
    shoulder: f32,
    scale: f32,
}

impl Worker {
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    fn take(&mut self, message: Message, now: Instant) {
        match message {
            Message::Pill(to, springs) => {
                self.goal = to;
                if self.stage == Stage::Set {
                    let (across, down) = springs.unzip();
                    self.pill.go(to, across, down);
                }
            }
            Message::Bubble(to, spring, from) => {
                if self.stage == Stage::Falling {
                    let from = from.or(self.waiting_bubble.and_then(|(_, _, from)| from));
                    self.waiting_bubble = Some((to, spring, from));
                    return;
                }
                if !self.shown {
                    return;
                }
                if let Some(from) = from {
                    self.bubble.go(from, None, None);
                }
                self.bubble.go(to, spring, spring);
            }
            Message::Shown(shown, plain) => {
                if shown == self.shown {
                    return;
                }
                self.shown = shown;
                self.plain = plain;
                self.since = now;
                self.announce = shown;
                if shown {
                    self.read_limit = ReadLimit::new(self.since);
                    self.retry_at = self.since;
                    self.screen_error = None;
                    if !self.has_picture {
                        self.fog.go(1.0, None);
                    }
                    self.come(plain);
                } else {
                    self.rim.finish();
                    self.leave(plain);
                }
            }
            Message::Rim(color, instant) => {
                self.rim.set(color, instant || !self.shown, now);
            }
            Message::Cheer => {
                self.gel.speed = -1.3;
            }
            Message::Press => {
                let mut point = POINT::default();
                let mut window = RECT::default();
                let found = unsafe {
                    GetCursorPos(&mut point).is_ok()
                        && GetWindowRect(self.hwnd(), &mut window).is_ok()
                };
                self.gel.speed = 1.1;
                if found {
                    self.light_at = Some((
                        (point.x - window.left) as f32,
                        (point.y - window.top) as f32,
                    ));
                    self.light_target = 1.0;
                }
            }
        }
    }

    fn middle(&self) -> f32 {
        self.drawing.size.0 as f32 / 2.0
    }

    fn come(&mut self, plain: bool) {
        // A notch reaches above the edge even while all of it is still there.
        let returns = match self.stage {
            Stage::Leaving { up } => !up || self.pill.now().top > 0.0,
            _ => false,
        };
        self.waiting_bubble = None;
        if plain || returns {
            // Called back before it was gone: it turns round where it is.
            self.stage = Stage::Set;
            self.neck.go(0.0, (!plain).then_some(CALM));
            return;
        }
        self.stage = Stage::Falling;
        let (middle, scale) = (self.middle(), self.scale);
        self.pill
            .go(drop_at(middle, -(DROP + 8.0) * scale, scale), None, None);
        self.bubble.go(Rounded::default(), None, None);
        let fall = Some(perceived(0.16, 0.28));
        self.pill
            .go(drop_at(middle, DROP_TOP * scale, scale), fall, fall);
        self.neck.go(1.0, None);
    }

    fn leave(&mut self, plain: bool) {
        self.waiting_bubble = None;
        if plain {
            self.stage = Stage::Set;
            return;
        }
        self.stage = Stage::Leaving { up: false };
        let (middle, scale) = (self.middle(), self.scale);
        let top = (DROP_TOP - 2.0) * scale;
        let gather = Some(perceived(0.15, 0.0));
        self.pill.go(drop_at(middle, top, scale), gather, gather);
        let bubble = self.bubble.now();
        if bubble.width > 0.5 {
            let inside = Rounded {
                left: middle,
                top: top + DROP * scale / 2.0,
                ..Rounded::default()
            };
            self.bubble.go(inside, gather, gather);
        }
        self.neck.go(1.0, Some(perceived(0.09, 0.0)));
    }

    /// Goes on to the next stage when it is time.
    fn advance(&mut self, now: Instant) {
        let age = now.saturating_duration_since(self.since);
        match self.stage {
            Stage::Falling if age >= SPREAD_AFTER => {
                self.stage = Stage::Set;
                self.pill.go(
                    self.goal,
                    Some(perceived(0.20, 0.20)),
                    Some(perceived(0.23, 0.18)),
                );
                self.neck.go(0.0, Some(perceived(0.13, 0.0)));
                if let Some((to, spring, from)) = self.waiting_bubble.take() {
                    self.bubble.go(from.unwrap_or_default(), None, None);
                    self.bubble.go(to, spring, spring);
                }
            }
            Stage::Leaving { up: false } if age >= GATHER_FOR => {
                self.stage = Stage::Leaving { up: true };
                let rise = Some(perceived(0.18, 0.0));
                // Aimed well past the edge, so it does not slow down on its way out.
                let above = drop_at(self.middle(), -2.4 * DROP * self.scale, self.scale);
                self.pill.go(above, rise, rise);
            }
            _ => {}
        }
    }

    /// Returns whether anything of the glass moves.
    fn step(&mut self, seconds: f32, now: Instant) -> bool {
        self.advance(now);
        (self.gel.rate, self.gel.damping) = (17.0, 0.42);
        let gel = self.gel.at != 0.0 || self.gel.speed != 0.0;
        if gel {
            self.gel.step(seconds);
            if self.gel.at.abs() < 0.0008 && self.gel.speed.abs() < 0.02 {
                (self.gel.at, self.gel.speed) = (0.0, 0.0);
            }
        }
        self.pill.step(seconds)
            | self.bubble.step(seconds)
            | self.neck.step_fine(seconds)
            | self.fog.step_fine(seconds)
            | self.step_light(seconds)
            | self.rim.step(now)
            | gel
            | (self.stage != Stage::Set)
    }

    /// Returns whether the light changed.
    fn step_light(&mut self, seconds: f32) -> bool {
        if self.light == 0.0 && self.light_target == 0.0 {
            return false;
        }
        let rate = if self.light_target > 0.0 {
            LIGHT_RISE
        } else {
            LIGHT_FADE
        };
        self.light += (self.light_target - self.light) * (1.0 - (-rate * seconds).exp());
        if self.light_target > 0.0 && self.light > 0.95 {
            self.light_target = 0.0;
        } else if self.light_target == 0.0 && self.light < 0.01 {
            self.light = 0.0;
        }
        true
    }

    /// Starts to look at the screen on a thread that ends when it is done. If nobody
    /// waits for the answer any more, it is let go of there.
    fn open_aside(&self) -> Result<Receiver<Opened>> {
        let (window, device, size) = (self.hwnd, self.drawing.device.clone(), self.drawing.size);
        let (answer, opening) = mpsc::channel();
        std::thread::Builder::new()
            .name("liquid glass screen".into())
            .spawn(move || {
                let opened = Screen::open(HWND(window as *mut _), &device, size);
                let _ = answer.send(Opened(opened));
            })
            .map_err(|_| Error::new(E_FAIL, "no thread to read the screen"))?;
        Ok(opening)
    }

    fn look_behind(&mut self, area: RECT, wait_ms: u32) -> Result<bool> {
        if self.frozen && self.has_picture {
            std::thread::sleep(Duration::from_millis(u64::from(wait_ms)));
            return Ok(false);
        }
        let mut window = RECT::default();
        unsafe { GetWindowRect(self.hwnd(), &mut window)? };
        // On another part of the screen, or another screen, all of it is new.
        if self
            .screen
            .as_ref()
            .is_some_and(|screen| screen.window != window)
        {
            self.screen = None;
            self.retry_at = Instant::now();
        }
        if self.screen.is_none() {
            if self.read_limit.expired(Instant::now(), self.has_picture) {
                return Err(self
                    .screen_error
                    .take()
                    .unwrap_or_else(|| Error::new(E_FAIL, "the screen did not open in time")));
            }
            if Instant::now() < self.retry_at {
                std::thread::sleep(Duration::from_millis(u64::from(wait_ms)));
                return Ok(false);
            }
            // It takes a tenth of a second, in which the glass would stand still.
            let opened = match &self.opening {
                Some(opening) => match opening.try_recv() {
                    Ok(opened) => opened.0,
                    Err(TryRecvError::Empty) => {
                        std::thread::sleep(Duration::from_millis(u64::from(wait_ms.min(4))));
                        return Ok(false);
                    }
                    Err(TryRecvError::Disconnected) => Err(Error::from(E_FAIL)),
                },
                None => {
                    self.opening = Some(self.open_aside()?);
                    return Ok(false);
                }
            };
            self.opening = None;
            match opened {
                Ok(screen) => self.screen = Some(screen),
                Err(error) => {
                    let now = Instant::now();
                    if self.read_limit.expired(now, self.has_picture) {
                        return Err(error);
                    }
                    self.screen_error = Some(error);
                    self.retry_at = now + REOPEN_EVERY;
                    return Ok(false);
                }
            }
        }
        let Some(screen) = &mut self.screen else {
            return Ok(false);
        };
        match screen.read(&self.drawing, area, wait_ms) {
            Ok(new) => {
                let now = Instant::now();
                self.has_picture |= new;
                self.read_limit.read(now, !screen.first);
                if !screen.first {
                    self.screen_error = None;
                    self.worked.store(true, Ordering::Relaxed);
                } else if self.read_limit.gives_nothing(now, self.has_picture) {
                    return Err(self
                        .screen_error
                        .take()
                        .unwrap_or_else(|| Error::new(E_FAIL, "the screen gave no picture")));
                }
                Ok(new)
            }
            // The resolution, the desktop or a full screen app changed.
            Err(error) if error.code() == DXGI_ERROR_ACCESS_LOST => {
                let now = Instant::now();
                if self.read_limit.expired(now, self.has_picture) {
                    return Err(error);
                }
                self.screen = None;
                self.screen_error = Some(error);
                self.retry_at = now + Duration::from_millis(30);
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    /// Ends stay round all the way between a drop and a pill, whose heights differ.
    fn roundness(&self, pill: Rounded) -> f32 {
        let half = pill.width.min(pill.height) / 2.0;
        let round = match self.stage {
            Stage::Falling => 1.0,
            Stage::Set if self.goal.radius * 2.0 >= self.goal.height - 1.0 => {
                // From an open view the corners are on their way to it.
                let tall = pill.height / (DROP * 1.2 * self.scale).max(self.goal.height);
                (2.0 - tall).clamp(0.0, 1.0)
            }
            Stage::Set => 0.0,
            Stage::Leaving { .. } => {
                let drop = DROP * self.scale;
                1.0 - ((pill.width - drop) / (2.5 * drop)).clamp(0.0, 1.0)
            }
        };
        let own = pill.radius.min(half);
        own + (half - own) * round
    }

    fn pose(&self) -> Pose {
        let mut pill = with_foot(self.pill.now(), self.scale);
        if self.stage != Stage::Set || self.neck.at > 0.05 {
            let speed = self.pill.top.speed.abs() / self.scale;
            pill = drawn_out(
                pill,
                (speed * 0.00035).min(0.22) * self.neck.at.clamp(0.0, 1.0),
            );
        }
        pill = drawn_out(pill, -self.gel.at);
        pill.radius = self.roundness(pill);
        let off = pill.top / (NECK_BREAKS_AT * self.scale);
        let neck = NECK * self.scale * self.neck.at.max(0.0) * (1.0 - off).clamp(0.0, 1.0);
        let (width, height) = self.drawing.size;
        let mut area = [0.0, 0.0, width as f32, height as f32];
        if let Some(screen) = &self.screen {
            let (x, y) = (screen.at.x as f32, screen.at.y as f32);
            area = [
                x,
                y,
                x + (screen.part.right - screen.part.left) as f32,
                y + (screen.part.bottom - screen.part.top) as f32,
            ];
        }
        let (x, y) = self.light_at.unwrap_or_default();
        let reach = (0.9 * pill.width.max(pill.height) / self.scale).clamp(36.0, 180.0);
        Pose {
            pill,
            bubble: self.bubble.now(),
            shoulder: curves(pill, self.shoulder),
            scale: self.scale,
            light: [x, y, reach * self.scale, 0.16 * self.light],
            area,
            neck,
            fog: self.fog.at.clamp(0.0, 1.0),
            rim: self.rim.light(),
        }
    }

    fn show(&self, constants: Option<&Constants>) -> Result<()> {
        unsafe {
            let texture: ID3D11Texture2D = self.swap_chain.GetBuffer(0)?;
            match constants {
                Some(constants) => self.drawing.draw(&texture, constants)?,
                None => self.drawing.clear(&texture)?,
            }
            self.swap_chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    fn tell(&self, what: isize) {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.island as *mut _)),
                MSG_LIQUID,
                WPARAM(self.id),
                LPARAM(what),
            );
        }
    }

    fn clear_fog(&mut self) {
        if self.fog.target > 0.0 {
            self.fog.go(0.0, (!self.plain).then(|| perceived(0.2, 0.0)));
        }
    }

    fn run(&mut self) -> Result<()> {
        let mut last = Instant::now();
        let mut drawn = None;
        let mut drawn_area = None;
        let mut nudged = last;
        // How much work the glass does, for a look at a new build.
        let count = std::env::args().any(|arg| arg == "--liquid-stats");
        let (mut loops, mut pictures, mut draws, mut told) = (0, 0, 0, Instant::now());
        loop {
            if count && told.elapsed() > Duration::from_secs(2) {
                eprintln!("liquid: {loops} looks, {pictures} new pictures, {draws} draws");
                (loops, pictures, draws, told) = (0, 0, 0, Instant::now());
            }
            loops += 1;
            // Hidden: let go of the screen and wait without any work at all.
            if !self.shown && (self.plain || self.since.elapsed() > REST_AFTER) {
                self.screen = None;
                self.opening = None;
                self.has_picture &= self.frozen;
                self.light = 0.0;
                self.light_target = 0.0;
                self.gel = Axis::default();
                self.show(None)?;
                drawn = None;
                drawn_area = None;
                self.tell(RESTING);
                while !self.shown {
                    let Ok(message) = self.messages.recv() else {
                        return Ok(());
                    };
                    self.take(message, Instant::now());
                }
                last = Instant::now();
            }
            loop {
                match self.messages.try_recv() {
                    Ok(message) => self.take(message, Instant::now()),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return Ok(()),
                }
            }
            let seconds = last.elapsed().as_secs_f32().min(0.1);
            last = Instant::now();
            // The way in does not wait for a picture, as the drop is black at first
            // anyway. Only tests do, whose one picture must not show the drop.
            let moving = if self.has_picture || !self.frozen {
                self.step(seconds, last)
            } else {
                if self.shown {
                    self.since = last;
                }
                true
            };
            let area = news_bounds(&self.pose(), self.drawing.size);
            let news = self.look_behind(area, if moving { 0 } else { FRAME_WAIT_MS })?;
            if news {
                pictures += 1;
                self.clear_fog();
            }
            // On a screen where nothing moves no picture would come, so give Windows
            // a reason to make one. This also goes for a screen that was opened again.
            let waiting = self.screen.as_ref().is_some_and(|screen| screen.first);
            if waiting && nudged.elapsed() > NUDGE_EVERY {
                self.show(drawn.as_ref())?;
                nudged = Instant::now();
            }
            if !self.has_picture && self.frozen {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            if std::mem::take(&mut self.announce) {
                self.tell(ARRIVING);
                if count {
                    eprintln!("liquid: starts after {:?}", self.since.elapsed());
                }
            }
            let wanted = constants(&self.pose(), &self.look, self.drawing.size);
            if news || drawn != Some(wanted) {
                if self.has_picture {
                    self.drawing.refresh_picture(news, drawn_area, area);
                }
                self.show(Some(&wanted))?;
                draws += 1;
                drawn = Some(wanted);
                drawn_area = Some(area);
                if !moving {
                    std::thread::sleep(STILL_FRAME.saturating_sub(last.elapsed()));
                }
            } else if moving {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

/// The renderer's side of the glass. Dropping it ends the thread.
pub struct Liquid {
    /// Tells the message of this glass from that of one replaced since.
    pub id: usize,
    window: HWND,
    _target: DesktopWindowTarget,
    worked: Arc<AtomicBool>,
    messages: Sender<Message>,
    rim: Cell<(Option<[u8; 3]>, bool)>,
}

impl Liquid {
    /// `size` is that of the window, `shoulder` that of a notch's curves, both in
    /// pixels.
    pub fn start(
        hwnd: HWND,
        compositor: &Compositor,
        size: (u32, u32),
        scale: f32,
        shoulder: f32,
    ) -> Result<Self> {
        unsafe {
            let (mut adapter, output) =
                output_of(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))?;
            let (mut device, mut context) = device_on(&adapter)?;
            // On a laptop with two graphics chips Windows may name the fast one as the
            // screen's while it hangs on the other. Only the attempt tells. The glass is
            // then drawn where the screen is, and lets the fast one sleep.
            if duplicate(&output, &device)
                .is_err_and(|error| error.code() == DXGI_ERROR_UNSUPPORTED)
                && let Ok(saving) = saving_adapter()
                && let Ok(made) = device_on(&saving)
            {
                (device, context) = made;
                adapter = saving;
            }
            let factory: IDXGIFactory2 = adapter.GetParent()?;
            let swap_chain = factory.CreateSwapChainForComposition(
                &device,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: size.0,
                    Height: size.1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                },
                None,
            )?;
            // One frame waiting at most, so the glass keeps up with its content.
            if let Ok(device) = device.cast::<IDXGIDevice1>() {
                let _ = device.SetMaximumFrameLatency(1);
            }

            let surface = compositor
                .cast::<ICompositorInterop>()?
                .CreateCompositionSurfaceForSwapChain(&swap_chain)?;
            let brush = compositor.CreateSurfaceBrushWithSurface(&surface)?;
            brush.SetStretch(CompositionStretch::None)?;
            brush.SetHorizontalAlignmentRatio(0.0)?;
            brush.SetVerticalAlignmentRatio(0.0)?;
            let visual = compositor.CreateSpriteVisual()?;
            visual.SetBrush(&brush)?;
            visual.SetSize(Vector2 {
                X: size.0 as f32,
                Y: size.1 as f32,
            })?;

            // A window of its own, that no click ever stops at: the island's is cut to
            // the pill, which would take away the shadow and the drop.
            let window = glass_window(hwnd)?;
            let target = compositor
                .cast::<ICompositorDesktopInterop>()?
                .CreateDesktopWindowTarget(window, true)
                .and_then(|target| target.SetRoot(&visual).map(|()| target))
                .inspect_err(|_| {
                    let _ = DestroyWindow(window);
                })?;

            let (messages, inbox) = mpsc::channel();
            let worked = Arc::new(AtomicBool::new(false));
            let seen = Arc::clone(&worked);
            let island = hwnd.0 as isize;
            let glass = window.0 as isize;
            static IDS: AtomicUsize = AtomicUsize::new(1);
            let id = IDS.fetch_add(1, Ordering::Relaxed);
            std::thread::Builder::new()
                .name("liquid glass".into())
                .spawn(move || {
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
                    let now = Instant::now();
                    let ended = Drawing::new(&device, &context, size).and_then(|drawing| {
                        Worker {
                            hwnd: glass,
                            island,
                            id,
                            messages: inbox,
                            drawing,
                            swap_chain,
                            screen: None,
                            opening: None,
                            read_limit: ReadLimit::new(now),
                            retry_at: now,
                            screen_error: None,
                            frozen: std::env::args().any(|arg| arg == "--capturable"),
                            worked: seen,
                            has_picture: false,
                            pill: Moving::default(),
                            bubble: Moving::default(),
                            goal: Rounded::default(),
                            waiting_bubble: None,
                            stage: Stage::Set,
                            neck: Axis::default(),
                            fog: Axis::default(),
                            gel: Axis::default(),
                            announce: false,
                            plain: true,
                            shown: false,
                            since: now,
                            light: 0.0,
                            light_target: 0.0,
                            light_at: None,
                            rim: Rim::default(),
                            look: Look::default(),
                            shoulder,
                            scale,
                        }
                        .run()
                    });
                    if let Err(error) = ended {
                        eprintln!("liquid glass stopped: {error}");
                        let _ = PostMessageW(
                            Some(HWND(island as *mut _)),
                            MSG_LIQUID,
                            WPARAM(id),
                            LPARAM(0),
                        );
                    }
                })
                .map_err(|_| {
                    let _ = DestroyWindow(window);
                    Error::new(E_FAIL, "no thread for the glass")
                })?;
            Ok(Self {
                id,
                window,
                _target: target,
                worked,
                messages,
                rim: Cell::default(),
            })
        }
    }

    // A thread that has ended says so with a message of its own.
    fn send(&self, message: Message) {
        let _ = self.messages.send(message);
    }

    /// Whether it has shown anything since it started.
    pub fn has_worked(&self) -> bool {
        self.worked.load(Ordering::Relaxed)
    }

    pub fn move_pill(&self, to: Rounded, springs: Option<(Spring, Spring)>) {
        self.send(Message::Pill(to, springs.filter(|_| !reduced_motion())));
    }

    pub fn move_bubble(&self, to: Rounded, spring: Option<Spring>, from: Option<Rounded>) {
        let spring = spring.filter(|_| !reduced_motion());
        self.send(Message::Bubble(to, spring, from));
    }

    pub fn set_rim(&self, color: Option<[u8; 3]>, instant: bool) {
        let instant = instant || reduced_motion();
        if self.rim.replace((color, instant)) != (color, instant) {
            self.send(Message::Rim(color, instant));
        }
    }

    /// Comes or goes. `beside` is the island's window, which stays above the glass.
    pub fn set_shown(&self, shown: bool, beside: HWND) {
        if shown {
            self.place(beside, true);
        }
        self.send(Message::Shown(shown, reduced_motion()));
    }

    /// Puts the glass right under the island again, which may have been raised.
    pub fn follow(&self, beside: HWND) {
        self.place(beside, false);
    }

    fn place(&self, beside: HWND, show: bool) {
        let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        if show {
            flags |= SWP_SHOWWINDOW;
        }
        unsafe {
            let _ = SetWindowPos(self.window, Some(beside), 0, 0, 0, 0, flags);
        }
    }

    /// Nothing is left of it to see. An empty window over a game costs it time.
    pub fn put_away(&self) {
        unsafe {
            let _ = ShowWindow(self.window, SW_HIDE);
        }
    }

    pub fn cheer(&self) {
        if !reduced_motion() {
            self.send(Message::Cheer);
        }
    }

    pub fn press(&self) {
        if !reduced_motion() {
            self.send(Message::Press);
        }
    }
}

impl Drop for Liquid {
    fn drop(&mut self) {
        // The thread may still draw once more; its swap chain outlives the window.
        unsafe {
            let _ = DestroyWindow(self.window);
        }
    }
}

unsafe extern "system" fn glass_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// A window over the island's that only shows. Input goes through to what is below.
fn glass_window(island: HWND) -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        // Registering it again fails, and does no harm.
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(glass_proc),
            hInstance: instance,
            lpszClassName: GLASS_CLASS,
            ..Default::default()
        });
        let mut place = RECT::default();
        GetWindowRect(island, &mut place)?;
        let window = CreateWindowExW(
            WS_EX_TOPMOST
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT,
            GLASS_CLASS,
            w!("Islora"),
            WS_POPUP,
            place.left,
            place.top,
            place.right - place.left,
            place.bottom - place.top,
            None,
            None,
            Some(instance),
            None,
        )?;
        let _ = SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA);
        if !std::env::args().any(|arg| arg == "--capturable") {
            // Without this the glass would see itself, and must not start.
            if let Err(error) = SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE) {
                let _ = DestroyWindow(window);
                return Err(error);
            }
        }
        Ok(window)
    }
}

#[cfg(test)]
mod tests;
