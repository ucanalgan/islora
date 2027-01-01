use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

use super::super::compositor::{
    CONTENT_OFF_GLASS_FADE, CONTENT_ON_GLASS_DELAY, CONTENT_ON_GLASS_FADE, FADE_IN, FADE_IN_DELAY,
    FADE_OUT,
};
use super::super::spring::{CALM, LIVELY, glass_grows, glass_shrinks, trailing};
use std::path::PathBuf;

use super::*;

const SIZE: (u32, u32) = (690, 330);
const SCALE: f32 = 1.5;
type Picture = Vec<[u8; 4]>;

const COMPACT: Rounded = Rounded {
    left: 187.0,
    top: 12.0,
    width: 315.0,
    height: 54.0,
    radius: 27.0,
};
const OPEN: Rounded = Rounded {
    left: 45.0,
    top: 12.0,
    width: 600.0,
    height: 255.0,
    radius: 63.0,
};

const ALERT: Rounded = Rounded {
    left: 105.0,
    top: 12.0,
    width: 480.0,
    height: 99.0,
    radius: 49.5,
};

struct Bench {
    drawing: Drawing,
    target: ID3D11Texture2D,
    staging: ID3D11Texture2D,
}

impl Bench {
    /// The software device, so the tests need no graphics card.
    fn new(size: (u32, u32)) -> Self {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .unwrap();
            let device = device.unwrap();
            let texture = |usage, bind: i32, access: i32| {
                let mut texture = None;
                device
                    .CreateTexture2D(
                        &D3D11_TEXTURE2D_DESC {
                            Width: size.0,
                            Height: size.1,
                            MipLevels: 1,
                            ArraySize: 1,
                            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            SampleDesc: DXGI_SAMPLE_DESC {
                                Count: 1,
                                Quality: 0,
                            },
                            Usage: usage,
                            BindFlags: bind as u32,
                            CPUAccessFlags: access as u32,
                            ..Default::default()
                        },
                        None,
                        Some(&mut texture),
                    )
                    .unwrap();
                texture.unwrap()
            };
            let target = texture(D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET.0, 0);
            let staging = texture(D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0);
            Self {
                drawing: Drawing::new(&device, &context.unwrap(), size).unwrap(),
                target,
                staging,
            }
        }
    }

    fn put(&self, picture: &[[u8; 4]]) {
        assert_eq!(
            picture.len(),
            (self.drawing.size.0 * self.drawing.size.1) as usize
        );
        unsafe {
            self.drawing.context.UpdateSubresource(
                &self.drawing.back,
                0,
                None,
                picture.as_ptr().cast(),
                self.drawing.size.0 * 4,
                0,
            );
        }
    }

    /// Waits for the answer however long the computer takes.
    fn has_changed(&self, area: RECT) -> bool {
        self.drawing
            .has_changed_within(area, Duration::MAX)
            .unwrap()
    }

    fn draw(&self, pose: &Pose, look: &Look) -> Picture {
        self.drawing.take_picture();
        self.draw_current(pose, look)
    }

    fn draw_current(&self, pose: &Pose, look: &Look) -> Picture {
        self.drawing
            .draw(&self.target, &constants(pose, look, self.drawing.size))
            .unwrap();
        let context = &self.drawing.context;
        let (width, height) = (self.drawing.size.0 as usize, self.drawing.size.1 as usize);
        unsafe {
            context.CopyResource(&self.staging, &self.target);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut map))
                .unwrap();
            let mut out = Vec::with_capacity(width * height);
            for row in 0..height {
                let start = map.pData.cast::<u8>().add(row * map.RowPitch as usize);
                out.extend_from_slice(std::slice::from_raw_parts(start.cast::<[u8; 4]>(), width));
            }
            context.Unmap(&self.staging, 0);
            out
        }
    }
}

fn pose(pill: Rounded, bubble: Rounded) -> Pose {
    Pose {
        pill,
        bubble,
        shoulder: 0.0,
        scale: SCALE,
        light: [0.0; 4],
        area: [0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32],
        neck: 0.0,
        fog: 0.0,
        rim: [0.0; 4],
    }
}

/// Without its shadow, so that only the glass itself is there.
fn bare() -> Look {
    Look {
        shadow: 0.0,
        ..Look::default()
    }
}

/// A glass thread's worker that nobody runs, with a picture already behind it.
fn worker(size: (u32, u32), scale: f32) -> (Worker, Sender<Message>) {
    let bench = Bench::new(size);
    let (messages, inbox) = mpsc::channel();
    let now = Instant::now();
    let swap_chain = unsafe {
        let factory: IDXGIFactory2 = CreateDXGIFactory1::<IDXGIFactory2>().unwrap();
        factory
            .CreateSwapChainForComposition(
                &bench.drawing.device,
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
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                },
                None,
            )
            .unwrap()
    };
    let worker = Worker {
        hwnd: 0,
        island: 0,
        id: 0,
        messages: inbox,
        drawing: bench.drawing,
        swap_chain,
        screen: None,
        opening: None,
        read_limit: ReadLimit::new(now),
        retry_at: now,
        screen_error: None,
        frozen: true,
        worked: Arc::default(),
        has_picture: true,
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
        shoulder: 0.0,
        scale,
    };
    (worker, messages)
}

/// Plays `script`, messages at their time in milliseconds, and returns how the
/// glass stood every sixtieth of a second. The time is made up, so a busy
/// computer changes nothing.
fn play(worker: &mut Worker, script: Vec<(u64, Message)>, length: u64) -> Vec<Pose> {
    let start = Instant::now();
    let mut script = script.into_iter().peekable();
    let mut poses = Vec::new();
    let mut last = start;
    for frame in 0..length * 60 / 1000 {
        let now = start + Duration::from_micros(frame * 16_667);
        while let Some((_, message)) = script.next_if(|(at, _)| *at <= frame * 1000 / 60) {
            worker.take(message, now);
        }
        worker.step((now - last).as_secs_f32(), now);
        last = now;
        poses.push(worker.pose());
    }
    poses
}

fn plain(color: [u8; 4]) -> Picture {
    vec![color; (SIZE.0 * SIZE.1) as usize]
}

fn stripes() -> Picture {
    (0..SIZE.0 * SIZE.1)
        .map(|index| {
            if (index % SIZE.0 / 12).is_multiple_of(2) {
                [30, 30, 30, 255]
            } else {
                [120, 110, 90, 255]
            }
        })
        .collect()
}

fn at(picture: &[[u8; 4]], x: u32, y: u32) -> [u8; 4] {
    picture[(y * SIZE.0 + x) as usize]
}

fn brightness([blue, green, red, _]: [u8; 4]) -> f32 {
    (0.2126 * f32::from(red) + 0.7152 * f32::from(green) + 0.0722 * f32::from(blue)) / 255.0
}

/// WCAG contrast of white text over a colour.
fn contrast_with_white([blue, green, red, _]: [u8; 4]) -> f32 {
    let linear = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    1.05 / (0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue) + 0.05)
}

#[test]
fn glass_stays_inside_its_shape() {
    let bench = Bench::new(SIZE);
    bench.put(&stripes());
    let out = bench.draw(&pose(COMPACT, Rounded::default()), &bare());
    assert_eq!(at(&out, 344, 39)[3], 255);
    for (x, y) in [
        (344, 8),
        (344, 70),
        (180, 39),
        (510, 39),
        (189, 14),
        (5, 300),
    ] {
        assert_eq!(at(&out, x, y), [0; 4], "{x},{y}");
    }
    // Premultiplied: no colour may be stronger than its cover.
    assert!(out.iter().all(|[b, g, r, a]| b.max(g).max(r) <= a));
}

#[test]
fn white_text_stays_readable_over_any_page() {
    let bench = Bench::new(SIZE);
    for page in [
        [255, 255, 255, 255],
        [0, 255, 255, 255],
        [255, 255, 0, 255],
        [200, 200, 200, 255],
        [0, 0, 0, 255],
    ] {
        bench.put(&plain(page));
        // How far from the rim text stays, in DIPs, round corners included.
        for (shape, margin) in [(COMPACT, 6.0), (ALERT, 10.0), (OPEN, 12.0)] {
            let glass = with_foot(shape, SCALE);
            let out = bench.draw(&pose(glass, Rounded::default()), &Look::default());
            let inside = |x: u32, y: u32| {
                let (half_x, half_y) = (shape.width / 2.0, shape.height / 2.0);
                let qx = (x as f32 - shape.left - half_x).abs() - half_x + shape.radius;
                let qy = (y as f32 - shape.top - half_y).abs() - half_y + shape.radius;
                let past = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0);
                shape.radius - past >= margin * SCALE
            };
            let worst = (0..SIZE.1)
                .flat_map(|y| (0..SIZE.0).map(move |x| (x, y)))
                .filter(|&(x, y)| inside(x, y))
                .map(|(x, y)| contrast_with_white(at(&out, x, y)))
                .fold(f32::MAX, f32::min);
            assert!(worst >= 4.5, "{page:?} {shape:?}: {worst}");
        }
    }
}

#[test]
fn the_rim_bends_and_the_middle_does_not() {
    let bench = Bench::new(SIZE);
    bench.put(&stripes());
    let look = Look {
        frost: 0.0,
        split: 0.0,
        head: 0.3,
        ..Look::default()
    };
    let bent = bench.draw(&pose(OPEN, Rounded::default()), &look);
    let flat = bench.draw(&pose(OPEN, Rounded::default()), &Look { bend: 0.0, ..look });
    let differs = |x: u32| {
        (100..180)
            .map(|y| (brightness(at(&bent, x, y)) - brightness(at(&flat, x, y))).abs())
            .fold(0.0, f32::max)
    };
    // A pull of 15 DIPs at the left edge moves stripes 8 DIPs wide.
    assert!((47..60).any(|x| differs(x) > 0.05));
    assert!((200..480).all(|x| differs(x) < 0.01));
}

#[test]
fn text_under_the_edge_does_not_part_into_a_rainbow() {
    let bench = Bench::new(SIZE);
    for (paper, stroke) in [(255, 30), (24, 215)] {
        // Lines two pixels thick, moved on so that each meets the lens differently.
        for shift in 0..12 {
            let page: Picture = (0..SIZE.1)
                .flat_map(|y| {
                    let c = if (y + shift) % 12 < 2 { stroke } else { paper };
                    vec![[c, c, c, 255]; SIZE.0 as usize]
                })
                .collect();
            bench.put(&page);
            let out = bench.draw(
                &pose(with_foot(OPEN, SCALE), Rounded::default()),
                &Look::default(),
            );
            let most = out
                .iter()
                .map(|[b, g, r, _]| b.max(g).max(r) - b.min(g).min(r))
                .max()
                .unwrap();
            assert!(most <= 48, "paper {paper}, shift {shift}: {most}");
        }
    }
}

#[test]
fn vivid_light_stays_on_the_pill_edge() {
    let bench = Bench::new(SIZE);
    let bubble = Rounded {
        left: 514.0,
        top: COMPACT.top,
        width: 54.0,
        height: 54.0,
        radius: 27.0,
    };
    bench.put(&plain([18, 18, 18, 255]));
    let look = Look::default();
    let pose = pose(COMPACT, bubble);
    let clear = bench.draw(&pose, &look);
    let rim = [1.0, 159.0 / 255.0, 10.0 / 255.0, 0.5];
    let vivid = bench.draw_current(&Pose { rim, ..pose }, &look);

    let [b, g, r, a] = at(&clear, 344, 13);
    assert!(r.abs_diff(g) <= 3 && g.abs_diff(b) <= 3 && r > 25);
    let [blue, green, red, alpha] = at(&vivid, 344, 13);
    assert_eq!(alpha, a);
    assert!(red > green && green > blue && red - blue > 15);
    let difference = |y| {
        let [b, _, r, _] = at(&clear, 344, y);
        let [blue, _, red, _] = at(&vivid, 344, y);
        u16::from(r.abs_diff(red)) + u16::from(b.abs_diff(blue))
    };
    assert!(difference(13) > difference(19) && difference(19) > difference(25));
    for y in 27..51 {
        assert_eq!(at(&vivid, 344, y), at(&clear, 344, y));
    }
    for x in 514..568 {
        for y in 12..66 {
            assert_eq!(at(&vivid, x, y), at(&clear, x, y));
        }
    }

    let open = Pose {
        pill: with_foot(OPEN, SCALE),
        bubble: Rounded::default(),
        ..pose
    };
    let clear = bench.draw_current(&open, &look);
    let vivid = bench.draw_current(&Pose { rim, ..open }, &look);
    let foot = (open.pill.top + open.pill.height) as u32;
    for y in foot - 6..foot {
        assert_eq!(at(&vivid, 344, y), at(&clear, 344, y));
    }
}

#[test]
fn the_vivid_rim_keeps_white_text_readable() {
    let bench = Bench::new(SIZE);
    for page in [[255, 255, 255, 255], [0, 255, 255, 255], [0, 0, 0, 255]] {
        bench.put(&plain(page));
        bench.drawing.take_picture();
        for rim in [[1.0, 1.0, 1.0, 0.5], [1.0, 0.8, 0.25, 0.5]] {
            let compact = pose(COMPACT, Rounded::default());
            let out = bench.draw_current(&Pose { rim, ..compact }, &Look::default());
            for x in 215..475 {
                for y in 21..57 {
                    let contrast = contrast_with_white(at(&out, x, y));
                    assert!(contrast >= 4.5, "{page:?} {rim:?} {x},{y}: {contrast}");
                }
            }
        }
    }
}

#[test]
fn the_rim_fades_then_the_worker_has_nothing_to_draw() {
    let (mut worker, _) = worker(SIZE, SCALE);
    let now = Instant::now();
    worker.take(Message::Rim(Some([255, 0, 0]), false), now);
    assert_eq!(worker.pose().rim, [1.0, 0.0, 0.0, 0.5]);
    worker.take(Message::Shown(true, true), now);
    worker.take(Message::Pill(COMPACT, None), now);
    worker.take(Message::Rim(Some([0, 0, 255]), false), now);
    let start = worker.rim.fade.unwrap().0;
    assert!(worker.step(0.15, start + Duration::from_millis(150)));
    assert_eq!(worker.pose().rim, [0.5, 0.0, 0.5, 0.5]);
    assert!(!worker.step(0.15, start + Duration::from_millis(300)));
    assert_eq!(worker.pose().rim, [0.0, 0.0, 1.0, 0.5]);

    worker.take(Message::Rim(None, false), now);
    let start = worker.rim.fade.unwrap().0;
    assert!(worker.step(0.15, start + Duration::from_millis(150)));
    assert_eq!(worker.pose().rim, [0.0, 0.0, 1.0, 0.25]);
    assert!(!worker.step(0.15, start + Duration::from_millis(300)));
    let wanted = constants(&worker.pose(), &worker.look, SIZE);
    assert_eq!(wanted.rim, [0.0; 4]);
    assert!(!worker.step(1.0, start + Duration::from_secs(1)));
    assert_eq!(constants(&worker.pose(), &worker.look, SIZE), wanted);

    worker.take(Message::Rim(Some([0, 255, 0]), false), now);
    assert!(worker.rim.fade.is_some());
    worker.take(Message::Rim(Some([0, 255, 0]), true), now);
    assert!(worker.rim.fade.is_none());
    assert_eq!(worker.pose().rim, [0.0, 1.0, 0.0, 0.5]);

    worker.take(Message::Rim(None, false), now);
    worker.take(Message::Shown(false, false), now);
    assert!(worker.rim.fade.is_none());
    assert_eq!(worker.pose().rim, [0.0; 4]);
}

#[test]
fn pill_and_bubble_melt_only_when_they_are_near() {
    let bench = Bench::new(SIZE);
    bench.put(&stripes());
    let gap = |gap: f32| {
        let bubble = Rounded {
            left: COMPACT.left + COMPACT.width + gap,
            top: COMPACT.top,
            width: 54.0,
            height: 54.0,
            radius: 27.0,
        };
        let out = bench.draw(&pose(COMPACT, bubble), &bare());
        at(&out, (COMPACT.left + COMPACT.width + gap / 2.0) as u32, 39)[3]
    };
    assert_eq!(gap(3.0), 255);
    // At rest, 8 DIPs apart, they are two again.
    assert_eq!(gap(8.0 * SCALE), 0);
}

#[test]
fn a_notch_runs_into_the_top_of_the_screen() {
    let bench = Bench::new(SIZE);
    bench.put(&stripes());
    let notch = Rounded {
        top: -19.0,
        height: 73.0,
        radius: 19.0,
        ..COMPACT
    };
    let mut pose = pose(notch, Rounded::default());
    let square = bench.draw(&pose, &bare());
    pose.shoulder = 12.0;
    let curved = bench.draw(&pose, &bare());
    let beside = notch.left as u32 - 2;
    assert_eq!(at(&square, beside, 1)[3], 0);
    assert_eq!(at(&curved, beside, 1)[3], 255);
    assert_eq!(at(&curved, beside, 14)[3], 0);
    assert_eq!(
        at(&curved, (notch.left + notch.width) as u32 + 1, 1)[3],
        255
    );
}

#[test]
fn only_a_different_picture_counts_as_changed() {
    let bench = Bench::new(SIZE);
    let mut picture = stripes();
    bench.put(&picture);
    bench.drawing.take_picture();
    assert!(!bench.has_changed(full_rect(SIZE)));
    bench.put(&picture);
    assert!(!bench.has_changed(full_rect(SIZE)));
    picture[(200 * SIZE.0 + 300) as usize] = [255; 4];
    bench.put(&picture);
    assert!(bench.has_changed(full_rect(SIZE)));
}

#[test]
fn one_lost_screen_recovers() {
    let start = Instant::now();
    let mut limit = ReadLimit::new(start);
    limit.read(start, true);
    let reopened = start + Duration::from_secs(2);
    assert!(!limit.expired(reopened, true));
    limit.read(reopened, false);
    limit.read(reopened + Duration::from_millis(30), true);
    assert!(!limit.expired(start + GIVE_UP_AFTER, true));
}

#[test]
fn a_screen_that_is_always_lost_gives_up() {
    let start = Instant::now();
    for (has_picture, after) in [(false, NO_START_AFTER), (true, GIVE_UP_AFTER)] {
        let mut limit = ReadLimit::new(start);
        for ms in (0..after.as_millis() as u64).step_by(30) {
            let now = start + Duration::from_millis(ms);
            assert!(!limit.expired(now, has_picture));
            // A newly opened screen gives no frame before access is lost again.
            limit.read(now, false);
        }
        assert!(limit.expired(start + after + Duration::from_millis(1), has_picture));
    }
}

#[test]
fn an_opening_that_never_answers_gives_up() {
    let start = Instant::now();
    let limit = ReadLimit::new(start);
    assert!(!limit.expired(start + NO_START_AFTER / 2, false));
    assert!(limit.expired(start + NO_START_AFTER + Duration::from_millis(1), false));
    assert!(!limit.expired(start + NO_START_AFTER, true));
    assert!(limit.expired(start + GIVE_UP_AFTER + Duration::from_millis(1), true));
}

#[test]
fn a_still_screen_never_gives_up() {
    let start = Instant::now();
    let mut limit = ReadLimit::new(start);
    for ms in (0..360_000).step_by(16) {
        let now = start + Duration::from_millis(ms);
        assert!(!limit.expired(now, true));
        limit.read(now, true);
    }
}

#[test]
fn a_still_screen_opened_again_keeps_the_old_picture() {
    let start = Instant::now();
    let limit = ReadLimit::new(start);
    let later = start + Duration::from_secs(60);
    assert!(!limit.gives_nothing(later, true));
    // Without any picture there is nothing to go on with.
    assert!(limit.gives_nothing(later, false));
    assert!(!limit.gives_nothing(start, false));
}

#[test]
fn only_an_empty_pool_means_no_new_frame() {
    assert_eq!(frame_or_none(Ok(7)).unwrap(), Some(7));
    assert_eq!(frame_or_none::<u8>(Err(Error::empty())).unwrap(), None);
    for code in [DXGI_ERROR_ACCESS_LOST, E_FAIL] {
        let failed = frame_or_none::<u8>(Err(code.into())).unwrap_err();
        assert_eq!(failed.code(), code);
    }
}

#[test]
fn with_reduced_motion_the_first_picture_clears_the_fog_at_once() {
    let (mut glass, _messages) = worker(SIZE, SCALE);
    let now = Instant::now();
    glass.has_picture = false;
    glass.take(Message::Shown(true, true), now);
    assert_eq!(glass.fog.at, 1.0);
    glass.clear_fog();
    assert_eq!(glass.fog.at, 0.0);
    assert!(!glass.fog.step_fine(0.016));
}

#[test]
fn a_change_away_from_the_glass_is_no_news() {
    let bench = Bench::new(SIZE);
    let area = news_bounds(&pose(COMPACT, Rounded::default()), SIZE);
    let mut picture = plain([0, 0, 0, 255]);
    bench.put(&picture);
    bench.drawing.take_picture();
    picture[(300 * SIZE.0 + 344) as usize] = [255; 4];
    bench.put(&picture);
    assert!(!bench.has_changed(area));
    assert_eq!(
        FrameNews::of(
            &RECT {
                left: 344,
                top: 300,
                right: 345,
                bottom: 301
            },
            &area,
            &full_rect(SIZE)
        ),
        FrameNews::Away
    );
}

#[test]
fn a_change_under_the_rim_is_news() {
    let bench = Bench::new(SIZE);
    let area = news_bounds(&pose(COMPACT, Rounded::default()), SIZE);
    let mut picture = plain([0, 0, 0, 255]);
    bench.put(&picture);
    bench.drawing.take_picture();
    // Outside the pill, where the bent rim can still see it.
    picture[(39 * SIZE.0 + 172) as usize] = [255; 4];
    bench.put(&picture);
    assert!(bench.has_changed(area));
    assert_eq!(
        FrameNews::of(
            &RECT {
                left: 172,
                top: 39,
                right: 173,
                bottom: 40
            },
            &area,
            &full_rect(SIZE)
        ),
        FrameNews::Glass
    );
}

#[test]
fn a_change_missed_while_small_shows_when_it_opens() {
    let bench = Bench::new(SIZE);
    let small = news_bounds(&pose(COMPACT, Rounded::default()), SIZE);
    let open_pose = pose(with_foot(OPEN, SCALE), Rounded::default());
    let open = news_bounds(&open_pose, SIZE);
    let mut picture = plain([0, 0, 0, 255]);
    bench.put(&picture);
    let dark = bench.draw(&open_pose, &bare());
    bench.draw(&pose(COMPACT, Rounded::default()), &bare());
    for y in 250..300 {
        for x in 300..390 {
            picture[(y * SIZE.0 + x) as usize] = [255; 4];
        }
    }
    // The latest desktop is copied even when nothing under the small pill changed.
    bench.put(&picture);
    assert!(!bench.has_changed(small));
    assert!(bench.has_changed(open));
    // The screen is still now: no new frame arrives as the island opens.
    bench.drawing.refresh_picture(false, Some(small), open);
    assert!(!bench.has_changed(open));
    let latest = bench.draw_current(&open_pose, &bare());
    assert!(brightness(at(&latest, 344, 275)) > brightness(at(&dark, 344, 275)) + 0.1);
}

#[test]
fn springs_move_as_the_compositor_moves_them() {
    // Positions measured from a composition spring over 1000 px with a period
    // of 80 ms and a damping of 0.8, which passed its goal by 15 px.
    let measured = Spring {
        damping: 0.8,
        period: Duration::from_millis(80),
    };
    let mut axis = Axis::default();
    axis.go(1000.0, Some(measured));
    let mut top: f32 = 0.0;
    let mut steps = 0;
    while axis.step(1.0 / 165.0) {
        top = top.max(axis.at);
        steps += 1;
        assert!(steps < 400);
    }
    assert!((1013.0..1018.0).contains(&top), "{top}");
    assert_eq!(axis.at, 1000.0);

    // However it is cut into steps, it is in the same place at the same time.
    for spring in [LIVELY, CALM, trailing(LIVELY)] {
        let (mut coarse, mut fine) = (Axis::default(), Axis::default());
        coarse.go(300.0, Some(spring));
        fine.go(300.0, Some(spring));
        coarse.step(0.1);
        for _ in 0..100 {
            fine.step(0.001);
        }
        assert!((coarse.at - fine.at).abs() < 0.1);
    }
}

#[test]
fn a_window_partly_off_the_monitor_reads_only_what_is_there() {
    let monitor = RECT {
        left: 1920,
        top: 0,
        right: 2300,
        bottom: 1080,
    };
    let window = RECT {
        left: 1900,
        top: -10,
        right: 2590,
        bottom: 320,
    };
    let (part, at) = visible_part(&window, &monitor, SIZE).unwrap();
    assert_eq!(
        (part.left, part.top, part.right, part.bottom),
        (0, 0, 380, 320)
    );
    assert_eq!((at.x, at.y), (20, 10));
    let away = RECT {
        left: 5000,
        right: 5690,
        ..window
    };
    assert!(visible_part(&away, &monitor, SIZE).is_none());
}

#[test]
fn it_drops_out_of_the_edge_spreads_and_goes_back() {
    let (mut glass, _messages) = worker(SIZE, SCALE);
    let goal = Rounded {
        top: 15.0,
        ..COMPACT
    };
    let poses = play(
        &mut glass,
        vec![
            (0, Message::Shown(true, false)),
            (0, Message::Pill(goal, Some((LIVELY, LIVELY)))),
            (1500, Message::Shown(false, false)),
        ],
        2000,
    );
    // It starts above the screen and hangs on by a neck at first.
    assert!(
        poses[0].pill.top + poses[0].pill.height < 0.0,
        "{:?}",
        poses[0]
    );
    assert!(
        poses
            .iter()
            .any(|p| p.neck > 1.0 && p.pill.top + p.pill.height > 20.0)
    );
    // Then it is a ball of its own, before it spreads.
    assert!(poses[..8].iter().any(|p| {
        let round = p.pill.width / p.pill.height;
        p.pill.top > 0.0 && (round - 1.0).abs() < 0.2 && p.neck < 1.0
    }));
    // At rest it is where the island wants it.
    assert_eq!(poses[88].pill, goal);
    assert_eq!(poses[88].neck, 0.0);
    // And in the end it is gone.
    let end = poses.last().unwrap();
    assert!(end.pill.top + end.pill.height < 0.0, "{end:?}");
}

/// The text must not stand beside the glass while the drop still spreads.
#[test]
fn the_glass_is_wide_enough_once_the_text_shows() {
    let notch = Rounded {
        top: -44.0,
        height: 299.0,
        ..OPEN
    };
    let beside = Rounded {
        left: 510.0,
        top: 12.0,
        width: 54.0,
        height: 54.0,
        radius: 27.0,
    };
    for goal in [OPEN, notch] {
        let (mut glass, _messages) = worker(SIZE, SCALE);
        let across = glass_grows();
        let script = vec![
            (0, Message::Shown(true, false)),
            (0, Message::Pill(goal, Some((across, trailing(across))))),
            (0, Message::Bubble(beside, Some(across), None)),
        ];
        let poses = play(&mut glass, script, 500);
        let at = |time: Duration| &poses[(time.as_millis() as usize * 60).div_ceil(1000)];
        // A fade is half done after a fifth of its time.
        let half = at(CONTENT_ON_GLASS_DELAY + CONTENT_ON_GLASS_FADE / 5);
        let whole = at(CONTENT_ON_GLASS_DELAY + CONTENT_ON_GLASS_FADE);
        for (pose, part) in [(half, 0.92), (whole, 0.97)] {
            assert!(pose.pill.width > goal.width * part, "{pose:?}");
            assert!(pose.pill.height > goal.height * part, "{pose:?}");
            assert!(pose.bubble.width > beside.width * (part - 0.05), "{pose:?}");
        }
    }
}

/// It comes back from where it is instead of dropping in anew.
#[test]
fn a_notch_called_back_before_it_goes_up_turns_round() {
    let (mut glass, _messages) = worker(SIZE, SCALE);
    let now = Instant::now();
    let notch = Rounded {
        top: -44.0,
        height: 299.0,
        ..OPEN
    };
    glass.take(Message::Shown(true, true), now);
    glass.take(Message::Pill(notch, None), now);
    glass.take(Message::Shown(false, false), now);
    glass.step(0.02, now + Duration::from_millis(20));
    let left = glass.pill.now();
    assert!(left.top < 0.0);
    glass.take(Message::Shown(true, false), now);
    assert_eq!(glass.pill.now(), left);
    assert_eq!(glass.stage, Stage::Set);
}

#[test]
fn a_notch_has_its_curves_only_while_it_hangs_on_the_edge() {
    let (mut glass, _messages) = worker(SIZE, SCALE);
    glass.shoulder = 12.0;
    let notch = Rounded {
        top: -19.0,
        height: 73.0,
        radius: 19.0,
        ..COMPACT
    };
    let poses = play(
        &mut glass,
        vec![
            (0, Message::Shown(true, false)),
            (0, Message::Pill(notch, Some((LIVELY, LIVELY)))),
            (1500, Message::Shown(false, false)),
        ],
        2000,
    );
    assert_eq!(poses[88].pill, notch);
    assert_eq!(poses[88].shoulder, 12.0);
    // As a ball it has no straight sides up there for the curves to run into, on
    // its way in as well as on its way out.
    let balls = |poses: &[Pose]| {
        let free = poses
            .iter()
            .filter(|p| p.pill.top > 0.0 || p.pill.height < p.pill.radius * 2.0 + 1.0);
        free.clone()
            .for_each(|p| assert_eq!(p.shoulder, 0.0, "{p:?}"));
        free.count()
    };
    assert!(balls(&poses[..88]) > 0);
    assert!(balls(&poses[88..]) > 0);

    // Nothing is left on the screen where they would be.
    let ball = poses.iter().find(|p| p.pill.top > 9.0 && p.neck < 0.5);
    let ball = ball.unwrap();
    let bench = Bench::new(SIZE);
    bench.put(&stripes());
    let picture = bench.draw(ball, &bare());
    for x in 0..SIZE.0 {
        assert_eq!(at(&picture, x, 2)[3], 0, "{x} {ball:?}");
    }
}

#[test]
fn called_back_on_its_way_out_it_turns_round() {
    let (mut glass, _messages) = worker(SIZE, SCALE);
    let to = || Message::Pill(COMPACT, Some((LIVELY, LIVELY)));
    let poses = play(
        &mut glass,
        vec![
            (0, Message::Shown(true, false)),
            (0, to()),
            (900, Message::Shown(false, false)),
            (960, Message::Shown(true, false)),
            (960, to()),
        ],
        1900,
    );
    assert!(poses[54..].iter().all(|pose| pose.pill.top > 0.0));
    assert_eq!(poses.last().unwrap().pill, COMPACT);
}

#[test]
fn without_a_picture_the_glass_is_black_and_nothing_shows_through() {
    let bench = Bench::new(SIZE);
    bench.put(&plain([255, 255, 255, 255]));
    let foggy = Pose {
        fog: 1.0,
        ..pose(OPEN, Rounded::default())
    };
    let out = bench.draw(&foggy, &bare());
    for y in [40, 130, 230] {
        assert!(brightness(at(&out, 344, y)) < 0.13);
    }
}

#[test]
fn with_reduced_motion_it_is_just_there() {
    let (mut glass, _messages) = worker(SIZE, SCALE);
    let now = Instant::now();
    glass.take(Message::Shown(true, true), now);
    glass.take(Message::Pill(COMPACT, None), now);
    assert!(!glass.step(0.016, now));
    assert_eq!(glass.pose().pill, COMPACT);
    glass.take(Message::Shown(false, true), now);
    assert!(!glass.shown && glass.plain);
}

/// The way in, an opening and the way out, every frame as a raw picture in the
/// folder `ISLORA_LIQUID_GALLERY` names.
#[test]
#[ignore = "writes pictures"]
fn film() {
    let folder = PathBuf::from(std::env::var_os("ISLORA_LIQUID_GALLERY").unwrap());
    let size = (920, 480);
    let scale = 2.0;
    let open = Rounded {
        left: 60.0,
        top: 20.0,
        width: 800.0,
        height: 340.0,
        radius: 84.0,
    };
    let small = Rounded {
        left: 280.0,
        width: 360.0,
        height: 72.0,
        radius: 36.0,
        ..open
    };
    let grow = || Some((glass_grows(), trailing(glass_grows())));
    let (mut glass, _messages) = worker(size, scale);
    let poses = play(
        &mut glass,
        vec![
            (0, Message::Shown(true, false)),
            (0, Message::Pill(small, grow())),
            (1300, Message::Pill(open, grow())),
            (2300, Message::Shown(false, false)),
        ],
        2900,
    );
    let bench = Bench::new(size);
    for page in ["1-wallpaper", "2-white"] {
        let bytes = std::fs::read(folder.join(format!("{page}.bgra"))).unwrap();
        let mut picture: Picture = bytes.as_chunks::<4>().0.to_vec();
        picture.resize((size.0 * size.1) as usize, [128, 128, 128, 255]);
        bench.put(&picture);
        for (index, pose) in poses.iter().enumerate() {
            let out: Vec<u8> = bench
                .draw(pose, &Look::default())
                .into_iter()
                .flatten()
                .collect();
            std::fs::write(folder.join(format!("film-{page}-{index:03}.raw")), out).unwrap();
        }
    }
}

/// Draws the island over the pictures in the folder `ISLORA_LIQUID_GALLERY`
/// names: `*.bgra`, 920 by 440 pixels. Not a test, but the way to look at the
/// glass without a screen.
#[test]
#[ignore = "writes pictures"]
fn gallery() {
    use super::super::scene::{ClockText, Scene, bubble_painting};
    use super::super::text::Painter;
    use island_core::activity::{Activity, Bubble, Icon, Kind};
    use island_core::media::{MediaSnapshot, RepeatMode};
    use island_core::{Frame, Material, Pill, Presentation};

    let folder = PathBuf::from(std::env::var_os("ISLORA_LIQUID_GALLERY").unwrap());
    let size = (920, 440);
    let scale = 2.0;
    let bench = Bench::new(size);
    let cover: Arc<[u8]> = include_bytes!("../../../../../assets/sample-cover.png")
        .as_slice()
        .into();
    let media = MediaSnapshot {
        new_position: true,
        title: "Late Train Home".into(),
        artist: "Paper Lanterns".into(),
        playing: true,
        artwork: Some(cover.clone()),
        position_ms: 102_000,
        duration_ms: 243_000,
        rate: 1.0,
        sampled_at: 1_000,
        shuffle: Some(true),
        repeat: Some(RepeatMode::All),
        is_music: true,
        can_previous: true,
        can_next: true,
        can_seek: true,
    };
    let activity = Activity {
        leading: "Late Train Home".into(),
        title: "Late Train Home".into(),
        detail: "Paper Lanterns".into(),
        icon: Some(Icon::Music),
        media: Some(media),
        ..Activity::new(Kind::Media)
    };
    let clock = ClockText {
        time: "14:25".into(),
        date: "Tuesday, 22 December".into(),
    };
    let scene = |presentation| {
        let frame = Frame {
            presentation,
            activity: Some(activity.clone()),
            secondary: None,
            companion: None,
            home: None,
            panel: None,
            chime: false,
            wake_at: None,
        };
        let mut scene = Scene::new(&frame, &clock, 1_000, None, false);
        scene.set_artwork_accent(&cover, [255, 159, 10]);
        scene.fit = scene.fit(|text, size, _| text.len() as f32 * size * 0.54);
        scene
    };
    let compact = scene(Presentation::Compact);
    let open = scene(Presentation::Expanded);
    let small = Pill {
        width: compact.fit.width,
        ..Pill::COMPACT
    };

    let mut pages: Vec<PathBuf> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|end| end == "bgra"))
        .collect();
    pages.sort();
    for page in pages {
        let bytes = std::fs::read(&page).unwrap();
        let picture: Picture = bytes.as_chunks::<4>().0.to_vec();
        bench.put(&picture);
        let name = page.file_stem().unwrap().to_string_lossy().into_owned();
        for (what, scene, pill, gap, notch) in [
            ("pill", &compact, small, None, false),
            ("bubble", &compact, small, Some(8.0), false),
            ("melting", &compact, small, Some(1.5), false),
            ("open", &open, Pill::EXPANDED, None, false),
            ("notch", &compact, small, None, true),
        ] {
            let pill = pill.scaled(scale);
            let bubble = Pill::BUBBLE.scaled(scale);
            let slide = gap.map_or(0.0, |gap| (bubble.width + gap * scale) / 2.0);
            let left = (size.0 as f32 - pill.width) / 2.0 - slide;
            let top = if notch { 0.0 } else { 10.0 * scale };
            let (above, shape) = if notch {
                pill.as_notch(pill.height)
            } else {
                (top, pill)
            };
            let beside = gap.map(|gap| left + pill.width + gap * scale);
            let pose = Pose {
                pill: with_foot(
                    Rounded {
                        left,
                        top: above,
                        width: shape.width,
                        height: shape.height,
                        radius: shape.radius,
                    },
                    scale,
                ),
                bubble: beside.map_or(Rounded::default(), |left| Rounded {
                    left,
                    top,
                    width: bubble.width,
                    height: bubble.height,
                    radius: bubble.radius,
                }),
                shoulder: if notch { 8.0 * scale } else { 0.0 },
                scale,
                light: [0.0; 4],
                area: [0.0, 0.0, size.0 as f32, size.1 as f32],
                neck: 0.0,
                fog: 0.0,
                rim: [0.0; 4],
            };
            let out = bench.draw(&pose, &Look::default());
            let bytes: Vec<u8> = out.into_iter().flatten().collect();
            std::fs::write(folder.join(format!("{name}-{what}.glass")), bytes).unwrap();
            let content =
                scene.painting(pill, scale, shape.radius / scale, notch, Material::Liquid);
            let camera = bubble_painting(
                &Bubble::Symbol(Icon::Camera),
                bubble.width,
                scale,
                Material::Liquid,
            );
            let mut layers = vec![(&content, left, top)];
            if let Some(left) = beside {
                layers.push((&camera, left, top));
            }
            let path = folder.join(format!("{name}-{what}.text.png"));
            Painter::render_layers_to_png(
                size.0,
                size.1,
                [0.0; 4],
                &layers,
                &path.to_string_lossy(),
            )
            .unwrap();
        }
    }
}

/// Shows the open controls over the same pages as the gallery.
#[test]
#[ignore = "writes pictures"]
fn liquid_buttons() {
    use super::super::scene::{ClockText, Scene};
    use super::super::text::Painter;
    use island_core::layout::{LiquidLook, StartMode, TIMER_PRESETS};
    use island_core::media::{MediaSnapshot, RepeatMode};
    use island_core::quick_controls::{Page, RadioState};
    use island_core::scheduler::{QuickCalendarView, QuickControlsView};
    use island_core::{
        Activity, CalendarState, Frame, Icon, Kind, Material, PanelView, Pill, Presentation,
        TimerView,
    };

    let folder = PathBuf::from(std::env::var_os("ISLORA_LIQUID_GALLERY").unwrap());
    let size = (920, 440);
    let scale = 2.0;
    let bench = Bench::new(size);
    let clock = ClockText {
        time: String::new(),
        date: String::new(),
    };
    let scene = |activity, panel| {
        Scene::new(
            &Frame {
                presentation: Presentation::Expanded,
                activity,
                secondary: None,
                companion: None,
                home: None,
                panel,
                chime: false,
                wake_at: None,
            },
            &clock,
            1_000,
            None,
            false,
        )
    };
    let cover: Arc<[u8]> = include_bytes!("../../../../../assets/sample-cover.png")
        .as_slice()
        .into();
    let accent = [255, 159, 10];
    let media = MediaSnapshot {
        new_position: true,
        shuffle: Some(true),
        repeat: Some(RepeatMode::All),
        title: "Late Train Home".into(),
        artist: "Paper Lanterns".into(),
        playing: true,
        position_ms: 102_000,
        duration_ms: 243_000,
        rate: 1.0,
        sampled_at: 1_000,
        can_seek: true,
        is_music: true,
        can_previous: true,
        can_next: true,
        artwork: Some(cover.clone()),
    };
    let mut music = scene(Some(media.into_activity(1_000)), None);
    music.set_artwork_accent(&cover, accent);
    let timer = scene(
        Some(Activity {
            title: "14:32".into(),
            icon: Some(Icon::Timer),
            timer: Some(TimerView {
                running: true,
                has_controls: true,
                left: Some(580),
            }),
            ..Activity::new(Kind::TimerRunning)
        }),
        None,
    );
    let quick = scene(
        None,
        Some(PanelView::QuickControls(QuickControlsView {
            page: Page::Main,
            focused: None,
            calendar: QuickCalendarView {
                state: CalendarState::NotSet,
                coming: Vec::new(),
            },
            presets: TIMER_PRESETS,
            mode: StartMode::Timer,
            modes_offered: true,
            volume: Some((72, false)),
            brightness: Some(80),
            wifi: RadioState::On,
            bluetooth: RadioState::On,
            privacy: false,
        })),
    );
    let pill = Pill::EXPANDED.scaled(scale);
    let shape = Rounded {
        left: (size.0 as f32 - pill.width) / 2.0,
        top: 10.0 * scale,
        width: pill.width,
        height: pill.height,
        radius: pill.radius,
    };
    let pose = Pose {
        scale,
        area: [0.0, 0.0, size.0 as f32, size.1 as f32],
        ..pose(with_foot(shape, scale), Rounded::default())
    };
    let scenes = [("music", music), ("timer", timer), ("quick", quick)];
    for page in std::fs::read_dir(&folder).unwrap() {
        let page = page.unwrap().path();
        if page.extension().is_none_or(|end| end != "bgra") {
            continue;
        }
        let bytes = std::fs::read(&page).unwrap();
        assert_eq!(bytes.len(), (size.0 * size.1 * 4) as usize, "{page:?}");
        bench.put(bytes.as_chunks::<4>().0);
        let name = page.file_stem().unwrap().to_string_lossy();
        bench.drawing.take_picture();
        for (look, suffix) in [(LiquidLook::Clear, ""), (LiquidLook::Vivid, "-vivid")] {
            for (what, scene) in &scenes {
                let mut scene = scene.clone();
                scene.liquid_look = look;
                let mut rim = Rim::default();
                rim.set(scene.vivid_artwork_accent(look), true, Instant::now());
                let glass: Vec<u8> = bench
                    .draw_current(
                        &Pose {
                            rim: rim.light(),
                            ..pose
                        },
                        &Look::default(),
                    )
                    .into_iter()
                    .flatten()
                    .collect();
                std::fs::write(folder.join(format!("{name}-{what}{suffix}.glass")), &glass)
                    .unwrap();
                let content =
                    scene.painting(pill, scale, shape.radius / scale, false, Material::Liquid);
                let path = folder.join(format!("{name}-{what}{suffix}.text.png"));
                Painter::render_layers_to_png(
                    size.0,
                    size.1,
                    [0.0; 4],
                    &[(&content, shape.left, shape.top)],
                    &path.to_string_lossy(),
                )
                .unwrap();
            }
        }
    }
}

/// Plays the picture at the top of the README over `page.bgra` in the folder
/// `ISLORA_LIQUID_GALLERY` names. `scripts/readme_hero.py` makes that page, and
/// puts the frames together.
#[test]
#[ignore = "writes pictures"]
fn readme_hero() {
    use super::super::scene::{ClockText, Scene, WAVE_RESERVED, bubble_painting};
    use super::super::text::{Bounds, Painter, Painting, ShapeRun};
    use island_core::activity::{Activity, Bubble, Icon};
    use island_core::layout::{BUBBLE_GAP, TOP_MARGIN, WavePattern, WaveShape, WaveStyle};
    use island_core::media::{MediaSnapshot, RepeatMode};
    use island_core::{Frame, Material, Pill, Presentation};

    const LENGTH: u64 = 9_600;
    const TIMER: u64 = 2_300;
    const OPEN: u64 = 4_200;
    const CLOSE: u64 = 7_000;
    const LEAVE: u64 = 8_500;

    let folder = PathBuf::from(std::env::var_os("ISLORA_LIQUID_GALLERY").unwrap());
    let size = (690, 405);
    let cover: Arc<[u8]> = include_bytes!("../../../../../assets/sample-cover.png")
        .as_slice()
        .into();
    let accent = [255, 159, 10];
    let clock = ClockText {
        time: String::new(),
        date: String::new(),
    };
    let scene = |presentation, now| {
        let media = MediaSnapshot {
            new_position: true,
            title: "Late Train Home".into(),
            artist: "Paper Lanterns".into(),
            playing: true,
            artwork: Some(cover.clone()),
            position_ms: 102_000,
            duration_ms: 243_000,
            rate: 1.0,
            sampled_at: 0,
            shuffle: Some(true),
            repeat: Some(RepeatMode::All),
            is_music: true,
            can_previous: true,
            can_next: true,
            can_seek: true,
        };
        let frame = Frame {
            presentation,
            activity: Some(Activity {
                icon: Some(Icon::Music),
                ..media.into_activity(0)
            }),
            secondary: None,
            companion: None,
            home: None,
            panel: None,
            chime: false,
            wake_at: None,
        };
        let mut scene = Scene::new(&frame, &clock, now, None, true);
        scene.set_artwork_accent(&cover, accent);
        scene.fit = scene.fit(|text, size, _| text.len() as f32 * size * 0.52);
        scene
    };

    let small = Pill {
        width: scene(Presentation::Compact, 0).fit.width,
        ..Pill::COMPACT
    }
    .scaled(SCALE);
    let large = Pill::EXPANDED.scaled(SCALE);
    let round = Pill::BUBBLE.scaled(SCALE);
    let top = TOP_MARGIN * SCALE;
    let slide = (round.width + BUBBLE_GAP * SCALE) / 2.0;
    let place = |pill: Pill, slide: f32| Rounded {
        left: (size.0 as f32 - pill.width) / 2.0 - slide,
        top,
        width: pill.width,
        height: pill.height,
        radius: pill.radius,
    };
    let beside = Rounded {
        left: (size.0 as f32 + small.width) / 2.0 - slide + BUBBLE_GAP * SCALE,
        top: top + (small.height - round.height) / 2.0,
        width: round.width,
        height: round.height,
        radius: round.radius,
    };
    // It comes out of the end of the pill and goes back in there.
    let inside = |pill: Rounded| Rounded {
        left: pill.left + pill.width - pill.height / 2.0,
        top: top + pill.height / 2.0,
        ..Rounded::default()
    };
    let grow = || Some((glass_grows(), trailing(glass_grows())));
    let shrink = || Some((glass_shrinks(), trailing(glass_shrinks())));

    let (mut glass, _messages) = worker(size, SCALE);
    let poses = play(
        &mut glass,
        vec![
            (400, Message::Shown(true, false)),
            (400, Message::Pill(place(small, 0.0), grow())),
            (TIMER, Message::Pill(place(small, slide), grow())),
            (
                TIMER,
                Message::Bubble(beside, Some(glass_grows()), Some(inside(place(small, 0.0)))),
            ),
            (
                OPEN,
                Message::Bubble(inside(place(small, slide)), Some(CALM), None),
            ),
            (OPEN, Message::Pill(place(large, 0.0), grow())),
            (CLOSE, Message::Pill(place(small, 0.0), shrink())),
            (LEAVE, Message::Shown(false, false)),
        ],
        LENGTH,
    );

    let bench = Bench::new(size);
    let bytes = std::fs::read(folder.join("page.bgra")).unwrap();
    bench.put(bytes.as_chunks::<4>().0);
    let ramp = |now: u64, from: u64, delay: Duration, time: Duration| {
        let since = Duration::from_millis(now.saturating_sub(from)).saturating_sub(delay);
        since.div_duration_f32(time).min(1.0)
    };
    let brought = |now, from| ramp(now, from, FADE_IN_DELAY, FADE_IN);
    let taken = |now, from| ramp(now, from, Duration::ZERO, FADE_OUT);
    let shape = WaveShape::FluidWave.geometry();
    let mut list = String::new();
    for (index, pose) in poses.iter().enumerate().step_by(2) {
        let now = index as u64 * 1000 / 60;
        let hidden = !(400..LEAVE + REST_AFTER.as_millis() as u64).contains(&now);
        let shown = ramp(now, 400, CONTENT_ON_GLASS_DELAY, CONTENT_ON_GLASS_FADE)
            * (1.0 - ramp(now, LEAVE, Duration::ZERO, CONTENT_OFF_GLASS_FADE));
        let opened = brought(now, OPEN) * (1.0 - taken(now, CLOSE));
        let closed = (1.0 - taken(now, OPEN)) + brought(now, CLOSE);
        let out: Vec<u8> = if hidden {
            vec![0; (size.0 * size.1 * 4) as usize]
        } else {
            let look = Look::default();
            bench.draw(pose, &look).into_iter().flatten().collect()
        };
        std::fs::write(folder.join(format!("{index}.glass")), out).unwrap();
        list += &format!("{index},{}", if index % 6 == 0 { 34 } else { 33 });

        let middle = pose.pill.left + pose.pill.width / 2.0;
        let mut write = |name: &str, layers: &[(&Painting, f32, f32)], opacity: f32| {
            if hidden || opacity <= 0.0 {
                return;
            }
            let file = format!("{index}-{name}.png");
            let path = folder.join(&file);
            Painter::render_layers_to_png(
                size.0,
                size.1,
                [0.0; 4],
                layers,
                &path.to_string_lossy(),
            )
            .unwrap();
            list += &format!(",{file},{opacity}");
        };

        let left = middle - small.width / 2.0;
        let compact = scene(Presentation::Compact, now);
        let content = compact.painting(small, SCALE, small.radius / SCALE, false, Material::Liquid);
        let mut wave = Painting::default();
        let free = (WAVE_RESERVED - shape.total_width()) / 2.0 - 6.0;
        for bar in 0..shape.count {
            let style = WaveStyle::Normal;
            let (period, delay) = WavePattern::Drift.timing(style, bar, shape.count);
            let phase = now.saturating_sub(delay) as f32 / period as f32 * std::f32::consts::TAU;
            let high = style.low() + (style.high() - style.low()) * (0.5 - 0.5 * phase.cos());
            let (width, height) = (shape.element_width * SCALE, shape.height * SCALE * high);
            wave.shapes.push(ShapeRun {
                bounds: Bounds {
                    x: small.width - (WAVE_RESERVED - free) * SCALE
                        + bar as f32 * (shape.element_width + shape.gap) * SCALE,
                    y: (small.height - height) / 2.0,
                    width,
                    height,
                },
                radius: width / 2.0,
                fill: [1.0, 0.624, 0.039, 1.0],
                border: None,
            });
        }
        let at = pose.pill.top;
        write(
            "small",
            &[(&content, left, at), (&wave, left, at)],
            shown * closed.min(1.0),
        );

        let open = scene(Presentation::Expanded, now);
        let content = open.painting(large, SCALE, large.radius / SCALE, false, Material::Liquid);
        write(
            "open",
            &[(&content, middle - large.width / 2.0, at)],
            opened,
        );

        let bubble = Bubble::Count {
            value: "12".into(),
            icon: None,
            ring: Some(64),
        };
        let content = bubble_painting(&bubble, round.width, SCALE, Material::Liquid);
        write(
            "bubble",
            &[(&content, pose.bubble.left, pose.bubble.top)],
            brought(now, TIMER) * (1.0 - taken(now, OPEN)),
        );
        list.push('\n');
    }
    std::fs::write(folder.join("frames.csv"), list).unwrap();
}
