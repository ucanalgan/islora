#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(dead_code)] // Symbols are ready for the island layouts to use.
pub enum Symbol {
    Play,
    Pause,
    Previous,
    Next,
    Shuffle,
    Repeat,
    Sliders,
    Close,
    Wifi,
    Bluetooth,
    Volume,
    Muted,
    Brightness,
    Timer,
    Calendar,
    Locked,
    Unlocked,
    Settings,
    Camera,
    Microphone,
    Battery,
    Music,
}

#[allow(dead_code)] // The full set is used by the symbol sheet.
pub const ALL: [Symbol; 22] = [
    Symbol::Play,
    Symbol::Pause,
    Symbol::Previous,
    Symbol::Next,
    Symbol::Shuffle,
    Symbol::Repeat,
    Symbol::Sliders,
    Symbol::Close,
    Symbol::Wifi,
    Symbol::Bluetooth,
    Symbol::Volume,
    Symbol::Muted,
    Symbol::Brightness,
    Symbol::Timer,
    Symbol::Calendar,
    Symbol::Locked,
    Symbol::Unlocked,
    Symbol::Settings,
    Symbol::Camera,
    Symbol::Microphone,
    Symbol::Battery,
    Symbol::Music,
];

#[derive(Clone, Copy)]
pub(super) enum Paint {
    Winding,
    EvenOdd,
    Stroke(f32),
}

pub(super) struct Part {
    pub path: &'static str,
    pub paint: Paint,
}

const fn fill(path: &'static str) -> Part {
    Part {
        path,
        paint: Paint::Winding,
    }
}

const fn even_odd(path: &'static str) -> Part {
    Part {
        path,
        paint: Paint::EvenOdd,
    }
}

const fn stroke(path: &'static str, width: f32) -> Part {
    Part {
        path,
        paint: Paint::Stroke(width),
    }
}

static NEXT: &[Part] = &[
    fill(
        "M4 6.300v11.400c0 1.200 1.300 1.900 2.300 1.200l8.200-5.700c.9-.6.9-1.800 0-2.400L6.300 5.100C5.300 4.400 4 5.100 4 6.300z",
    ),
    fill(
        "M18.7 4.8h0a1.7 1.7 0 0 1 1.7 1.7v11a1.7 1.7 0 0 1 -1.7 1.7h0a1.7 1.7 0 0 1 -1.7 -1.7v-11a1.7 1.7 0 0 1 1.7 -1.7z",
    ),
];

impl Symbol {
    pub(super) fn parts(self) -> &'static [Part] {
        match self {
            Self::Play => {
                const {
                    &[fill(
                        "M8 5.6v12.8c0 1.3 1.4 2.1 2.500 1.400l9.700-6.400c1-.7 1-2.100 0-2.800L10.500 4.200C9.400 3.500 8 4.300 8 5.600z",
                    )]
                }
            }
            Self::Pause => {
                const {
                    &[
                        fill(
                            "M8.1 4h0.4a2.1 2.1 0 0 1 2.1 2.1v11.8a2.1 2.1 0 0 1 -2.1 2.1h-0.4a2.1 2.1 0 0 1 -2.1 -2.1v-11.8a2.1 2.1 0 0 1 2.1 -2.1z",
                        ),
                        fill(
                            "M15.5 4h0.4a2.1 2.1 0 0 1 2.1 2.1v11.8a2.1 2.1 0 0 1 -2.1 2.1h-0.4a2.1 2.1 0 0 1 -2.1 -2.1v-11.8a2.1 2.1 0 0 1 2.1 -2.1z",
                        ),
                    ]
                }
            }
            Self::Previous | Self::Next => NEXT,
            Self::Shuffle => {
                const {
                    &[
                        stroke(
                            "M3 7h3.500c2 0 3.300 1 4.300 2.700l1.900 3.600C13.700 15 15 16 17 16h3.500M3 16h3.500c1.300 0 2.400-.5 3.200-1.400M13.700 8.500C14.600 7.500 15.700 7 17 7h3.500",
                            2.6,
                        ),
                        stroke(
                            "M18.300 4.300 21 7l-2.700 2.700M18.300 13.300 21 16l-2.700 2.700",
                            2.6,
                        ),
                    ]
                }
            }
            Self::Repeat => {
                const {
                    &[
                        stroke(
                            "M4 11.500V10a4 4 0 0 1 4-4h11M20 12.500V14a4 4 0 0 1-4 4H5",
                            2.6,
                        ),
                        stroke(
                            "M16.500 3.200 19.300 6l-2.800 2.800M7.500 15.200 4.700 18l2.800 2.800",
                            2.6,
                        ),
                    ]
                }
            }
            Self::Sliders => {
                const {
                    &[
                        stroke("M4 8h5M15.500 8H20M4 16h4.500M15 16h5", 2.6),
                        fill("M9.3 8a3 3 0 1 0 6 0a3 3 0 1 0 -6 0z"),
                        fill("M8.7 16a3 3 0 1 0 6 0a3 3 0 1 0 -6 0z"),
                    ]
                }
            }
            Self::Close => const { &[stroke("M6.500 6.500l11 11M17.500 6.500l-11 11", 3.2)] },
            Self::Wifi => {
                const {
                    &[
                        stroke(
                            "M3.500 9.800a12.300 12.300 0 0 1 17 0M7.300 13.900a6.800 6.800 0 0 1 9.400 0",
                            3.0,
                        ),
                        fill("M9.8 18.2a2.2 2.2 0 1 0 4.4 0a2.2 2.2 0 1 0 -4.4 0z"),
                    ]
                }
            }
            Self::Bluetooth => const { &[stroke("M7 8l10 8-5 4.500v-17L17 8 7 16", 2.6)] },
            Self::Volume => {
                const {
                    &[
                        fill(
                            "M3 10v4c0 .8.700 1.500 1.500 1.500H7l4.300 3.700c.9.800 2.200.2 2.200-1V5.800c0-1.200-1.300-1.800-2.200-1L7 8.500H4.500C3.700 8.500 3 9.200 3 10z",
                        ),
                        stroke(
                            "M17 9.200a4.200 4.200 0 0 1 0 5.600M19.800 6.500a8 8 0 0 1 0 11",
                            2.6,
                        ),
                    ]
                }
            }
            Self::Muted => {
                const {
                    &[
                        fill(
                            "M3 10v4c0 .8.700 1.500 1.500 1.500H7l4.300 3.700c.9.800 2.200.2 2.200-1V5.800c0-1.200-1.300-1.800-2.200-1L7 8.500H4.500C3.700 8.500 3 9.200 3 10z",
                        ),
                        stroke("M16.5 9.5l5 5m0-5-5 5", 2.6),
                    ]
                }
            }
            Self::Brightness => {
                const {
                    &[
                        fill("M7.3 12a4.7 4.7 0 1 0 9.4 0a4.7 4.7 0 1 0 -9.4 0z"),
                        stroke(
                            "M12 2.600v1.200M12 20.200v1.200M2.600 12h1.200M20.200 12h1.200M5.400 5.400l.8.800M17.800 17.800l.8.800M5.400 18.600l.8-.8M17.800 6.200l.8-.8",
                            2.6,
                        ),
                    ]
                }
            }
            Self::Timer => {
                const {
                    &[even_odd(
                        "M9.500 1.800h5a1.200 1.200 0 0 1 0 2.400h-1.300v1.200a8.300 8.300 0 1 1-2.400 0V4.200H9.500a1.200 1.200 0 0 1 0-2.400zM12 8.300a1.300 1.300 0 0 0-1.300 1.300v4a1.300 1.300 0 0 0 2.600 0v-4A1.300 1.300 0 0 0 12 8.300z",
                    )]
                }
            }
            Self::Calendar => {
                const {
                    &[
                        even_odd(
                            "M7.500 2.500c.8 0 1.400.6 1.400 1.400V4h6.200v-.1a1.400 1.400 0 0 1 2.800 0v.2c1.800.4 3.100 2 3.100 3.900v8.500a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4V8c0-1.900 1.300-3.500 3.100-3.900v-.2c0-.8.6-1.400 1.400-1.400zM5.800 10v6.300c0 .8.600 1.400 1.400 1.400h9.600c.8 0 1.400-.6 1.400-1.400V10z",
                        ),
                        fill("M7.5 13.8a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0 -3 0z"),
                        fill("M12.5 13.8a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0 -3 0z"),
                    ]
                }
            }
            Self::Locked => {
                const {
                    &[
                        fill(
                            "M8.2 10.5h7.6a3.4 3.4 0 0 1 3.4 3.4v3.9a3.4 3.4 0 0 1 -3.4 3.4h-7.6a3.4 3.4 0 0 1 -3.4 -3.4v-3.9a3.4 3.4 0 0 1 3.4 -3.4z",
                        ),
                        stroke("M8 10.5v-3a4 4 0 0 1 8 0v3", 2.6),
                    ]
                }
            }
            Self::Unlocked => {
                const {
                    &[
                        fill(
                            "M8.2 10.5h7.6a3.4 3.4 0 0 1 3.4 3.4v3.9a3.4 3.4 0 0 1 -3.4 3.4h-7.6a3.4 3.4 0 0 1 -3.4 -3.4v-3.9a3.4 3.4 0 0 1 3.4 -3.4z",
                        ),
                        stroke("M8 10V7.500a4 4 0 0 1 7.700-1.500", 2.6),
                    ]
                }
            }
            Self::Settings => {
                const {
                    &[even_odd(
                        "M 10.467 2.603 h 3.026 l 0.534 2.225 1.691 0.712 1.958 -1.157 2.136 2.136 -1.157 1.958 0.712 1.691 2.225 0.534 v 3.026 l -2.225 0.534 -0.712 1.691 1.157 1.958 -2.136 2.136 -1.958 -1.157 -1.691 0.712 -0.534 2.225 h -3.026 l -0.534 -2.225 -1.691 -0.712 -1.958 1.157 -2.136 -2.136 1.157 -1.958 -0.712 -1.691 -2.225 -0.534 v -3.026 l 2.225 -0.534 0.712 -1.691 -1.157 -1.958 2.136 -2.136 1.958 1.157 1.691 -0.712 z M 11.98 8.922 a 3.293 3.293 0 1 0 0 6.586 3.293 3.293 0 0 0 0 -6.586 z",
                    )]
                }
            }
            Self::Camera => {
                const {
                    &[
                        even_odd(
                            "M9.300 4h5.400c.7 0 1.300.3 1.700.9l.9 1.300h.9A3.800 3.800 0 0 1 22 10v6.200a3.800 3.800 0 0 1-3.800 3.800H5.800A3.800 3.800 0 0 1 2 16.200V10a3.800 3.800 0 0 1 3.800-3.800h.9l.9-1.300c.4-.6 1-.9 1.700-.9zM12 8.700a4.200 4.200 0 1 0 0 8.400 4.200 4.200 0 0 0 0-8.400z",
                        ),
                        fill("M9.8 12.9a2.2 2.2 0 1 0 4.4 0a2.2 2.2 0 1 0 -4.4 0z"),
                    ]
                }
            }
            Self::Microphone => {
                const {
                    &[
                        fill(
                            "M12 2.3h0a4 4 0 0 1 4 4v4.7a4 4 0 0 1 -4 4h0a4 4 0 0 1 -4 -4v-4.7a4 4 0 0 1 4 -4z",
                        ),
                        stroke("M4.800 11.500a7.200 7.200 0 0 0 14.400 0M12 19v2.300", 2.6),
                    ]
                }
            }
            Self::Battery => {
                const {
                    &[
                        stroke(
                            "M6.1 6.5h9.3a3.6 3.6 0 0 1 3.6 3.6v3.8a3.6 3.6 0 0 1 -3.6 3.6h-9.3a3.6 3.6 0 0 1 -3.6 -3.6v-3.8a3.6 3.6 0 0 1 3.6 -3.6z",
                            2.2,
                        ),
                        fill(
                            "M6.7 9h5.6a1.7 1.7 0 0 1 1.7 1.7v2.6a1.7 1.7 0 0 1 -1.7 1.7h-5.6a1.7 1.7 0 0 1 -1.7 -1.7v-2.6a1.7 1.7 0 0 1 1.7 -1.7z",
                        ),
                        stroke("M21.700 10.600v2.800", 2.6),
                    ]
                }
            }
            Self::Music => {
                const {
                    &[
                        fill("M3.3 17.6a3.7 3.2 0 1 0 7.4 0a3.7 3.2 0 1 0 -7.4 0z"),
                        fill("M13.3 15.6a3.7 3.2 0 1 0 7.4 0a3.7 3.2 0 1 0 -7.4 0z"),
                        stroke("M9.500 17V6.800l10-2.200V15", 2.6),
                        fill("M8.300 6.200 20.700 3.400v4L8.300 10.200z"),
                    ]
                }
            }
        }
    }

    pub(super) fn mirrored(self) -> bool {
        self == Self::Previous
    }
}

pub(super) type Point = [f32; 2];

#[derive(Debug, PartialEq)]
pub(super) enum Segment {
    Move(Point),
    Line(Point),
    Cubic(Point, Point, Point),
    Arc {
        to: Point,
        radii: Point,
        rotation: f32,
        large: bool,
        clockwise: bool,
    },
    Close,
}

#[derive(Debug)]
pub(super) struct InvalidPath;

struct PathData<'a> {
    rest: &'a [u8],
    after_argument: bool,
}

impl PathData<'_> {
    fn space(&mut self) {
        while self.rest.first().is_some_and(u8::is_ascii_whitespace) {
            self.rest = &self.rest[1..];
        }
    }

    fn argument(&mut self) -> Result<(), InvalidPath> {
        self.space();
        if let Some(rest) = self.rest.strip_prefix(b",") {
            if !self.after_argument {
                return Err(InvalidPath);
            }
            self.rest = rest;
            self.space();
        }
        self.after_argument = true;
        Ok(())
    }

    fn number(&mut self) -> Result<f32, InvalidPath> {
        self.argument()?;
        let start = self.rest;
        self.sign();
        self.digits();
        if let Some(rest) = self.rest.strip_prefix(b".") {
            self.rest = rest;
            self.digits();
        }
        if matches!(self.rest.first(), Some(b'e' | b'E')) {
            self.rest = &self.rest[1..];
            self.sign();
            self.digits();
        }
        let value: f32 = std::str::from_utf8(&start[..start.len() - self.rest.len()])
            .map_err(|_| InvalidPath)?
            .parse()
            .map_err(|_| InvalidPath)?;
        value.is_finite().then_some(value).ok_or(InvalidPath)
    }

    fn sign(&mut self) {
        if matches!(self.rest.first(), Some(b'+' | b'-')) {
            self.rest = &self.rest[1..];
        }
    }

    fn digits(&mut self) {
        while self.rest.first().is_some_and(u8::is_ascii_digit) {
            self.rest = &self.rest[1..];
        }
    }

    fn flag(&mut self) -> Result<bool, InvalidPath> {
        self.argument()?;
        match self.rest {
            [flag @ (b'0' | b'1'), rest @ ..] => {
                self.rest = rest;
                Ok(*flag == b'1')
            }
            _ => Err(InvalidPath),
        }
    }

    fn point(&mut self, origin: Point) -> Result<Point, InvalidPath> {
        let x = self.number()?;
        let y = self.number()?;
        offset(origin, [x, y])
    }
}

fn offset([x, y]: Point, [dx, dy]: Point) -> Result<Point, InvalidPath> {
    let point = [x + dx, y + dy];
    point
        .iter()
        .all(|v| v.is_finite())
        .then_some(point)
        .ok_or(InvalidPath)
}

pub(super) fn parse(path: &str) -> Result<Vec<Segment>, InvalidPath> {
    let mut data = PathData {
        rest: path.as_bytes(),
        after_argument: false,
    };
    let mut segments = Vec::new();
    let mut command = 0;
    let mut current = [0., 0.];
    let mut start = current;
    let mut figure = false;
    let mut last_control: Option<Point> = None;
    loop {
        data.space();
        let Some(&next) = data.rest.first() else {
            break;
        };
        if next.is_ascii_alphabetic() {
            command = next;
            data.rest = &data.rest[1..];
            data.after_argument = false;
        }
        let origin = if command.is_ascii_lowercase() {
            current
        } else {
            [0., 0.]
        };
        let previous_control = last_control.take();
        let kind = command.to_ascii_uppercase();
        if segments.is_empty() && kind != b'M' {
            return Err(InvalidPath);
        }
        if !figure && !matches!(kind, b'M' | b'Z') {
            segments.push(Segment::Move(current));
            start = current;
            figure = true;
        }
        let segment = match kind {
            b'M' => {
                current = data.point(origin)?;
                start = current;
                figure = true;
                command = if command == b'm' { b'l' } else { b'L' };
                Segment::Move(current)
            }
            b'L' => {
                current = data.point(origin)?;
                Segment::Line(current)
            }
            b'H' => {
                current = offset([origin[0], current[1]], [data.number()?, 0.])?;
                Segment::Line(current)
            }
            b'V' => {
                current = offset([current[0], origin[1]], [0., data.number()?])?;
                Segment::Line(current)
            }
            b'C' | b'S' => {
                let first = if kind == b'C' {
                    data.point(origin)?
                } else if let Some([x, y]) = previous_control {
                    offset(current, [current[0] - x, current[1] - y])?
                } else {
                    current
                };
                let second = data.point(origin)?;
                current = data.point(origin)?;
                last_control = Some(second);
                Segment::Cubic(first, second, current)
            }
            b'A' => {
                let radii = [data.number()?.abs(), data.number()?.abs()];
                let rotation = data.number()?.rem_euclid(360.);
                let large = data.flag()?;
                let clockwise = data.flag()?;
                let to = data.point(origin)?;
                if to == current {
                    continue;
                }
                current = to;
                if radii.contains(&0.) {
                    Segment::Line(to)
                } else {
                    Segment::Arc {
                        to,
                        radii,
                        rotation,
                        large,
                        clockwise,
                    }
                }
            }
            b'Z' => {
                command = 0;
                if !figure {
                    continue;
                }
                current = start;
                figure = false;
                Segment::Close
            }
            _ => return Err(InvalidPath),
        };
        segments.push(segment);
    }
    if segments.is_empty() {
        Err(InvalidPath)
    } else {
        Ok(segments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_svg_commands_and_packed_numbers() {
        let relative =
            parse("m2 3 4-1 h2 v3 c1 2 3 4 5 6 s1 2 3 4 a2 3 30 01 4 5 z l-.5 1.5.5 2").unwrap();
        let absolute = parse(
            "M2 3 L6 2 H8 V5 C9 7 11 9 13 11 S14 13 16 15 A2 3 30 0 1 20 20 Z M2 3 L1.5 4.5 2 6.5",
        )
        .unwrap();
        assert_eq!(relative, absolute);
        assert_eq!(
            relative[5],
            Segment::Cubic([15., 13.], [14., 13.], [16., 15.])
        );
    }

    #[test]
    fn rejects_broken_paths() {
        for path in [
            "",
            "L1 2",
            "M1",
            "M0 0 C1 2",
            "M0 0 A1 2 0 2 0 1 2",
            "M0 0 Q1 2",
            "M0 0 Z 1 2",
            "M1e999 0",
            "M0 0,",
            "M,0 0",
        ] {
            assert!(parse(path).is_err(), "{path}");
        }
    }
}
