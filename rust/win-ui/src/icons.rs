//! Line icons drawn as Direct2D vector geometry, so they stay crisp at every size and DPI.
//!
//! Icon outlines are from Lucide (https://lucide.dev), the icon library the project already
//! uses (`lucide-react`), copied from its 24 x 24 path data:
//!
//! ISC License. Copyright (c) Lucide Icons and Contributors. Permission to use, copy, modify,
//! and/or distribute this software for any purpose with or without fee is hereby granted,
//! provided that the above copyright notice and this permission notice appear in all copies.
//! THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS
//! SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_POINT_2F, D2D_SIZE_F, D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
    D2D1_FILL_MODE_ALTERNATE, D2D1_FILL_MODE_WINDING,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND,
    D2D1_LINE_JOIN_ROUND, D2D1_QUADRATIC_BEZIER_SEGMENT, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, ID2D1Factory,
    ID2D1PathGeometry, ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Settings,
    ChevronUp,
    X,
    Message,
    Check,
    Terminal,
    AppWindow,
}

const ALL: [Icon; 7] = [
    Icon::Settings,
    Icon::ChevronUp,
    Icon::X,
    Icon::Message,
    Icon::Check,
    Icon::Terminal,
    Icon::AppWindow,
];

/// Lucide path data (`circle` and `rect` elements written as paths).
fn paths(icon: Icon) -> &'static [&'static str] {
    match icon {
        Icon::Settings => &[
            "M9.671 4.136a2.34 2.34 0 0 1 4.659 0 2.34 2.34 0 0 0 3.319 1.915 2.34 2.34 0 0 1 2.33 4.033 2.34 2.34 0 0 0 0 3.831 2.34 2.34 0 0 1-2.33 4.033 2.34 2.34 0 0 0-3.319 1.915 2.34 2.34 0 0 1-4.659 0 2.34 2.34 0 0 0-3.32-1.915 2.34 2.34 0 0 1-2.33-4.033 2.34 2.34 0 0 0 0-3.831A2.34 2.34 0 0 1 6.35 6.051a2.34 2.34 0 0 0 3.319-1.915",
            "M15 12a3 3 0 1 1-6 0a3 3 0 1 1 6 0",
        ],
        Icon::ChevronUp => &["m18 15-6-6-6 6"],
        Icon::X => &["M18 6 6 18", "m6 6 12 12"],
        Icon::Message => &[
            "M22 17a2 2 0 0 1-2 2H6.828a2 2 0 0 0-1.414.586l-2.202 2.202A.71.71 0 0 1 2 21.286V5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2z",
        ],
        Icon::Check => &["M20 6 9 17l-5-5"],
        Icon::Terminal => &["M12 19h8", "m4 17 6-6-6-6"],
        Icon::AppWindow => &[
            "M4 4h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z",
            "M10 4v4",
            "M2 8h20",
            "M6 4v4",
        ],
    }
}

/// One drawing step of an SVG path, in absolute coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Cubic([f32; 6]),
    Quad([f32; 4]),
    Arc {
        rx: f32,
        ry: f32,
        rotation: f32,
        large: bool,
        sweep: bool,
        x: f32,
        y: f32,
    },
    Close,
}

struct Tokens<'a> {
    s: &'a [u8],
    i: usize,
}

impl Tokens<'_> {
    fn skip_separators(&mut self) {
        while self.i < self.s.len()
            && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',')
        {
            self.i += 1;
        }
    }

    fn command(&mut self) -> Option<u8> {
        self.skip_separators();
        let c = *self.s.get(self.i)?;
        c.is_ascii_alphabetic().then(|| {
            self.i += 1;
            c
        })
    }

    fn at_number(&mut self) -> bool {
        self.skip_separators();
        self.s
            .get(self.i)
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.'))
    }

    /// An SVG number: a sign, digits with one dot, an exponent. A second dot or a sign starts
    /// the next number ("1.5.5" is 1.5 then 0.5; "2-3" is 2 then -3).
    fn number(&mut self) -> Result<f32, String> {
        self.skip_separators();
        let start = self.i;
        if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
            self.i += 1;
        }
        let mut dot = false;
        while let Some(&c) = self.s.get(self.i) {
            if c.is_ascii_digit() {
                self.i += 1;
            } else if c == b'.' && !dot {
                dot = true;
                self.i += 1;
            } else if matches!(c, b'e' | b'E') {
                self.i += 1;
                if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.s[start..self.i])
            .ok()
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| format!("bad number at {start}"))
    }

    /// An arc flag: a single 0 or 1, which may run into the next number ("01-2" is 0, 1, -2).
    fn flag(&mut self) -> Result<bool, String> {
        self.skip_separators();
        let c = self.s.get(self.i).copied();
        self.i += 1;
        match c {
            Some(b'0') => Ok(false),
            Some(b'1') => Ok(true),
            _ => Err(format!("bad arc flag at {}", self.i - 1)),
        }
    }
}

/// Parses SVG path data into absolute segments.
pub fn parse_path(d: &str) -> Result<Vec<Seg>, String> {
    let mut t = Tokens {
        s: d.as_bytes(),
        i: 0,
    };
    let mut out = Vec::new();
    let (mut cx, mut cy, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut last_ctrl: Option<(f32, f32, u8)> = None;
    let mut cmd = t.command().ok_or("path must start with a command")?;
    loop {
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (cx, cy) } else { (0.0, 0.0) };
        let upper = cmd.to_ascii_uppercase();
        match upper {
            b'M' | b'L' => {
                let (x, y) = (t.number()? + ox, t.number()? + oy);
                if upper == b'M' {
                    out.push(Seg::Move(x, y));
                    (sx, sy) = (x, y);
                    // Pairs after a moveto are linetos.
                    cmd = if rel { b'l' } else { b'L' };
                } else {
                    out.push(Seg::Line(x, y));
                }
                (cx, cy) = (x, y);
                last_ctrl = None;
            }
            b'H' => {
                cx = t.number()? + ox;
                out.push(Seg::Line(cx, cy));
                last_ctrl = None;
            }
            b'V' => {
                cy = t.number()? + oy;
                out.push(Seg::Line(cx, cy));
                last_ctrl = None;
            }
            b'C' | b'S' => {
                let (x1, y1) = if upper == b'C' {
                    (t.number()? + ox, t.number()? + oy)
                } else {
                    match last_ctrl {
                        Some((px, py, b'C')) => (2.0 * cx - px, 2.0 * cy - py),
                        _ => (cx, cy),
                    }
                };
                let (x2, y2) = (t.number()? + ox, t.number()? + oy);
                let (x, y) = (t.number()? + ox, t.number()? + oy);
                out.push(Seg::Cubic([x1, y1, x2, y2, x, y]));
                last_ctrl = Some((x2, y2, b'C'));
                (cx, cy) = (x, y);
            }
            b'Q' | b'T' => {
                let (x1, y1) = if upper == b'Q' {
                    (t.number()? + ox, t.number()? + oy)
                } else {
                    match last_ctrl {
                        Some((px, py, b'Q')) => (2.0 * cx - px, 2.0 * cy - py),
                        _ => (cx, cy),
                    }
                };
                let (x, y) = (t.number()? + ox, t.number()? + oy);
                out.push(Seg::Quad([x1, y1, x, y]));
                last_ctrl = Some((x1, y1, b'Q'));
                (cx, cy) = (x, y);
            }
            b'A' => {
                let (rx, ry, rotation) = (t.number()?, t.number()?, t.number()?);
                let (large, sweep) = (t.flag()?, t.flag()?);
                let (x, y) = (t.number()? + ox, t.number()? + oy);
                out.push(Seg::Arc {
                    rx: rx.abs(),
                    ry: ry.abs(),
                    rotation,
                    large,
                    sweep,
                    x,
                    y,
                });
                (cx, cy) = (x, y);
                last_ctrl = None;
            }
            b'Z' => {
                out.push(Seg::Close);
                (cx, cy) = (sx, sy);
                last_ctrl = None;
            }
            _ => return Err(format!("unsupported command {}", cmd as char)),
        }
        if upper != b'Z' && t.at_number() {
            continue; // the same command repeats
        }
        match t.command() {
            Some(next) => cmd = next,
            None if t.i >= t.s.len() => return Ok(out),
            None => return Err(format!("unexpected text at {}", t.i)),
        }
    }
}

fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

/// Builds the geometry of one path: hollow figures for stroked line icons, filled ones (with
/// SVG's nonzero or evenodd rule) for brand marks.
pub(crate) fn build(
    factory: &ID2D1Factory,
    segs: &[Seg],
    filled: bool,
    even_odd: bool,
) -> windows::core::Result<ID2D1PathGeometry> {
    let begin = if filled {
        D2D1_FIGURE_BEGIN_FILLED
    } else {
        D2D1_FIGURE_BEGIN_HOLLOW
    };
    // SAFETY: plain geometry construction; the sink is closed before the geometry is used.
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.SetFillMode(if even_odd {
            D2D1_FILL_MODE_ALTERNATE
        } else {
            D2D1_FILL_MODE_WINDING
        });
        let mut open = false;
        let mut start = pt(0.0, 0.0);
        for seg in segs {
            // SVG keeps drawing after a closepath without a moveto, from the closed figure's
            // start point; Direct2D needs a new figure there.
            if !open && !matches!(seg, Seg::Move(..) | Seg::Close) {
                sink.BeginFigure(start, begin);
                open = true;
            }
            match *seg {
                Seg::Move(x, y) => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    start = pt(x, y);
                    sink.BeginFigure(start, begin);
                    open = true;
                }
                Seg::Line(x, y) => sink.AddLine(pt(x, y)),
                Seg::Cubic([x1, y1, x2, y2, x, y]) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(x1, y1),
                    point2: pt(x2, y2),
                    point3: pt(x, y),
                }),
                Seg::Quad([x1, y1, x, y]) => {
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: pt(x1, y1),
                        point2: pt(x, y),
                    })
                }
                Seg::Arc {
                    rx,
                    ry,
                    rotation,
                    large,
                    sweep,
                    x,
                    y,
                } => sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: pt(x, y),
                    size: D2D_SIZE_F {
                        width: rx,
                        height: ry,
                    },
                    rotationAngle: rotation,
                    // Both use y-down coordinates: SVG's sweep flag 1 is clockwise.
                    sweepDirection: if sweep {
                        D2D1_SWEEP_DIRECTION_CLOCKWISE
                    } else {
                        D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                    },
                    arcSize: if large {
                        D2D1_ARC_SIZE_LARGE
                    } else {
                        D2D1_ARC_SIZE_SMALL
                    },
                }),
                Seg::Close => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        Ok(geometry)
    }
}

/// Every icon's geometry, built once (geometry does not depend on the render target), and the
/// round-capped stroke Lucide icons are drawn with.
pub struct IconSet {
    icons: Vec<(Icon, Vec<ID2D1PathGeometry>)>,
    stroke: ID2D1StrokeStyle,
}

impl IconSet {
    pub fn new(factory: &ID2D1Factory) -> Result<Self, String> {
        let mut icons = Vec::with_capacity(ALL.len());
        for icon in ALL {
            let mut parts = Vec::new();
            for d in paths(icon) {
                let segs = parse_path(d).map_err(|e| format!("{icon:?}: {e}"))?;
                let geometry = build(factory, &segs, false, false);
                parts.push(geometry.map_err(|e| format!("{icon:?}: {e}"))?);
            }
            icons.push((icon, parts));
        }
        let props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            ..Default::default()
        };
        // SAFETY: plain factory call with valid properties.
        let stroke = unsafe { factory.CreateStrokeStyle(&props, None) }
            .map_err(|e| format!("CreateStrokeStyle: {e}"))?;
        Ok(Self { icons, stroke })
    }

    /// Draws `icon` `size` DIP wide centred on (`cx`, `cy`), with a line `stroke` DIP wide.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        rt: &ID2D1RenderTarget,
        icon: Icon,
        (cx, cy): (f32, f32),
        size: f32,
        stroke: f32,
        brush: &ID2D1SolidColorBrush,
    ) {
        let Some((_, parts)) = self.icons.iter().find(|(i, _)| *i == icon) else {
            return;
        };
        let k = size / 24.0;
        let mut before = windows_numerics::Matrix3x2::default();
        // SAFETY: transform get/set and stroke drawing inside the caller's BeginDraw/EndDraw;
        // the previous transform is restored before returning.
        unsafe {
            rt.GetTransform(&mut before);
            let place = windows_numerics::Matrix3x2 {
                M11: k,
                M12: 0.0,
                M21: 0.0,
                M22: k,
                M31: cx - size / 2.0,
                M32: cy - size / 2.0,
            };
            rt.SetTransform(&(place * before));
            for g in parts {
                rt.DrawGeometry(g, brush, stroke / k, &self.stroke);
            }
            rt.SetTransform(&before);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_moves_continue_as_lines() {
        assert_eq!(
            parse_path("m18 15-6-6-6 6").unwrap(),
            vec![
                Seg::Move(18.0, 15.0),
                Seg::Line(12.0, 9.0),
                Seg::Line(6.0, 15.0)
            ]
        );
    }

    #[test]
    fn packed_numbers_and_arc_flags_are_split_like_svg_does() {
        let segs = parse_path("M2 21.286A.71.71 0 0 1 2 21.286a2 2 0 01-2 2").unwrap();
        assert_eq!(
            segs[1],
            Seg::Arc {
                rx: 0.71,
                ry: 0.71,
                rotation: 0.0,
                large: false,
                sweep: true,
                x: 2.0,
                y: 21.286
            }
        );
        assert_eq!(
            segs[2],
            Seg::Arc {
                rx: 2.0,
                ry: 2.0,
                rotation: 0.0,
                large: false,
                sweep: true,
                x: 0.0,
                y: 23.286
            }
        );
        assert_eq!(parse_path("M1.5.5h2").unwrap()[0], Seg::Move(1.5, 0.5));
    }

    #[test]
    fn smooth_curves_mirror_the_last_control_point_and_close_returns_home() {
        let segs = parse_path("M0 0C1 1 2 1 3 0S5 -1 6 0Z").unwrap();
        assert_eq!(segs[2], Seg::Cubic([4.0, -1.0, 5.0, -1.0, 6.0, 0.0]));
        assert_eq!(segs[3], Seg::Close);
        assert!(parse_path("M0 0 X 1").is_err());
    }

    #[test]
    fn every_icon_parses_and_stays_inside_its_24_unit_box() {
        for icon in ALL {
            for d in paths(icon) {
                let segs = parse_path(d).unwrap_or_else(|e| panic!("{icon:?}: {e}"));
                for seg in &segs {
                    let points: Vec<f32> = match seg {
                        Seg::Move(x, y) | Seg::Line(x, y) => vec![*x, *y],
                        Seg::Cubic(p) => p.to_vec(),
                        Seg::Quad(p) => p.to_vec(),
                        Seg::Arc { x, y, .. } => vec![*x, *y],
                        Seg::Close => vec![],
                    };
                    for v in points {
                        assert!((0.0..=24.0).contains(&v), "{icon:?}: {v} outside the box");
                    }
                }
            }
        }
    }
}
