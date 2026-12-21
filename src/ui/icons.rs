//! Filled outlines on the menu's 24-unit grid. Each shape is built once, including
//! the circular arcs and the inner contours that form transparent cutouts.
use super::paint::Canvas;
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    sync::LazyLock,
};
use tiny_skia::{Path, PathBuilder};

impl Canvas<'_> {
    pub(super) fn status_icon(
        &mut self,
        x: f32,
        y: f32,
        path: &Path,
        size: f32,
        color: u32,
        angle: f32,
        pivot: f32,
    ) {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(super::paint::rgba(color, self.alpha));
        let transform = self
            .transform()
            .pre_translate(x, y)
            .pre_scale(size / 24., size / 24.)
            .pre_translate(-12., -12.)
            .pre_rotate_at(angle, 12., pivot);
        self.pix
            .fill_path(path, &paint, tiny_skia::FillRule::EvenOdd, transform, None);
    }
    pub(super) fn vector_icon(&mut self, x: f32, y: f32, ch: char, size: f32, color: u32) -> bool {
        match ch {
            '\u{e7e7}' => {
                let k = size / 16.;
                let mut p = PathBuilder::new();
                p.move_to(x - 4. * k, y + 4. * k);
                p.cubic_to(
                    x - 10. * k,
                    y - 5. * k,
                    x + k,
                    y - 4. * k,
                    x + 6. * k,
                    y - 7. * k,
                );
                p.cubic_to(
                    x + 7. * k,
                    y + 3. * k,
                    x + 2. * k,
                    y + 8. * k,
                    x - 4. * k,
                    y + 4. * k,
                );
                p.move_to(x - 7. * k, y + 7. * k);
                p.line_to(x + 2. * k, y - 2. * k);
                self.path(p, color, 1., 1.35 * k);
            }
            '\u{e785}' | '\u{e72e}' => {
                self.status_icon(x, y, &SHIELD, size, color, 0., 12.);
                if ch == '\u{e72e}' {
                    let s = size / 24.;
                    self.line(x - 4. * s, y, x - s, y + 3. * s, 2. * s, 0, 1.);
                    self.line(x - s, y + 3. * s, x + 5. * s, y - 3. * s, 2. * s, 0, 1.);
                }
            }
            '\u{e823}' => self.menu_icon(x, y, '\u{e701}', size, color, -1.),
            _ => return false,
        }
        true
    }
}

// Absolute path commands. A takes a circular radius, large-arc flag, clockwise
// flag and endpoint; O is a complete circle.
enum Command {
    M(f32, f32),
    L(f32, f32),
    H(f32),
    V(f32),
    Q(f32, f32, f32, f32),
    C(f32, f32, f32, f32, f32, f32),
    A(f32, bool, bool, f32, f32),
    O(f32, f32, f32),
    Z,
}
use Command::*;

fn shape(commands: &[Command]) -> Path {
    let mut p = PathBuilder::new();
    for cmd in commands {
        match *cmd {
            M(x, y) => p.move_to(x, y),
            L(x, y) => p.line_to(x, y),
            H(x) => p.line_to(x, p.last_point().unwrap().y),
            V(y) => p.line_to(p.last_point().unwrap().x, y),
            Q(a, b, x, y) => p.quad_to(a, b, x, y),
            C(a, b, c, d, x, y) => p.cubic_to(a, b, c, d, x, y),
            A(r, large, cw, x, y) => arc_to(&mut p, r, large, cw, x, y),
            O(x, y, r) => p.push_circle(x, y, r),
            Z => p.close(),
        }
    }
    p.finish().expect("nonempty icon outline")
}

fn arc_to(p: &mut PathBuilder, radius: f32, large: bool, cw: bool, x: f32, y: f32) {
    let start = p.last_point().unwrap();
    let (dx, dy) = ((x - start.x) * 0.5, (y - start.y) * 0.5);
    // Widen too-small radii to the half-chord, as in WPF/SVG endpoint arcs.
    let half = dx.hypot(dy);
    let r = radius.max(half);
    let offset = (r * r - half * half).sqrt() / half * if large == cw { -1. } else { 1. };
    let (cx, cy) = (x - dx - dy * offset, y - dy + dx * offset);
    let angle = (start.y - cy).atan2(start.x - cx);
    let mut sweep = ((y - cy).atan2(x - cx) - angle).rem_euclid(TAU);
    if !cw {
        sweep -= TAU;
    }
    // Cubic approximation, split into at most quarter turns.
    let n = (sweep.abs() / FRAC_PI_2).ceil() as u32;
    let delta = sweep / n as f32;
    let k = (4. / 3.) * (delta / 4.).tan();
    let (mut a, mut b) = (start.x - cx, start.y - cy);
    for i in 1..=n {
        let (u, v) = if i == n {
            (x - cx, y - cy)
        } else {
            let (sin, cos) = (angle + i as f32 * delta).sin_cos();
            (r * cos, r * sin)
        };
        p.cubic_to(
            cx + a - k * b,
            cy + b + k * a,
            cx + u + k * v,
            cy + v - k * u,
            cx + u,
            cy + v,
        );
        (a, b) = (u, v);
    }
}

macro_rules! outline {
    ($name:ident: $($cmd:expr),+ $(,)?) => {
        pub(super) static $name: LazyLock<Path> = LazyLock::new(|| shape(&[$($cmd),+]));
    };
}

outline!(DOT: O(0.,0.,1.));
outline!(SHIELD: M(12.,1.), Q(16.,4.,21.,4.5),V(10.), Q(21.,19.,12.,23.), Q(3.,19.,3.,10.),V(4.5), Q(8.,4.,12.,1.), Z);
outline!(CAT: M(2.,5.), Q(2.,1.,5.,3.), L(9.,6.), Q(12.,5.,15.,6.), L(19.,3.), Q(22.,1.,22.,5.),
    V(13.), Q(22.,22.,12.,22.), Q(2.,22.,2.,13.), Z,
    M(4.,5.), V(13.), Q(4.,20.,12.,20.), Q(20.,20.,20.,13.), V(5.), L(15.5,8.), Q(12.,7.,8.5,8.), Z);
outline!(NOSE: M(10.,15.), H(14.), L(12.,17.), Z);
outline!(TIMER: O(12.,13.5,9.), M(10.7,6.7), H(13.3), V(14.7), H(10.7), Z);
outline!(RECORD: O(12.,12.,10.5), O(12.,12.,8.));
outline!(TRAY: M(2.,12.), L(5.,4.), H(19.), L(22.,12.), V(19.), Q(22.,21.,20.,21.), H(4.), Q(2.,21.,2.,19.), Z,
    M(5.,12.), H(8.), L(9.5,15.), H(14.5), L(16.,12.), H(19.), L(17.,6.5), H(7.), Z);
outline!(QR_CELL: M(0.,0.), H(8.), V(8.), H(0.), Z, M(2.6,2.6), H(5.4), V(5.4), H(2.6), Z);
outline!(QR_END: M(14.,14.), H(17.), V(19.), H(19.), V(22.), H(14.), Z, M(19.,14.), H(22.), V(17.), H(19.), Z);
outline!(GEAR: M(10.,1.), H(14.), L(14.7,3.8), L(15.9,4.3), L(18.4,2.9), L(21.1,5.6), L(19.7,8.1), L(20.2,9.3),
    L(23.,10.), V(14.), L(20.2,14.7), L(19.7,15.9), L(21.1,18.4), L(18.4,21.1), L(15.9,19.7), L(14.7,20.2),
    L(14.,23.), H(10.), L(9.3,20.2), L(8.1,19.7), L(5.6,21.1), L(2.9,18.4), L(4.3,15.9), L(3.8,14.7),
    L(1.,14.), V(10.), L(3.8,9.3), L(4.3,8.1), L(2.9,5.6), L(5.6,2.9), L(8.1,4.3), L(9.3,3.8), Z, O(12.,12.,4.3));
outline!(WAND: M(3.,3.), L(9.,4.4), L(14.8,1.4), L(15.3,8.), L(20.,12.4), L(13.7,14.2), L(11.,20.),
    L(7.4,14.7), L(1.,13.9), L(5.,8.9), Z, M(15.,16.7), L(17.,14.8), L(22.,20.), L(20.,22.), Z);
outline!(POWER: M(7.5,3.2), A(10.,true,false,16.5,3.2), L(15.2,6.), A(7.,true,true,8.8,6.), Z);
outline!(MONITOR: M(2.,4.), H(22.), Q(23.,4.,23.,5.), V(17.), H(1.), V(5.), Q(1.,4.,2.,4.), Z,
    M(4.,7.), V(14.), H(20.), V(7.), Z);
outline!(QUOTE: M(4.,3.), H(20.), Q(22.,3.,22.,5.), V(16.), Q(22.,18.,20.,18.), H(11.), L(5.,22.), V(18.), H(4.),
    Q(2.,18.,2.,16.), V(5.), Q(2.,3.,4.,3.), Z,
    M(6.,7.), H(11.), V(11.), L(8.,14.), H(5.5), L(7.5,11.), H(6.), Z,
    M(13.,7.), H(18.), V(11.), L(15.,14.), H(12.5), L(14.5,11.), H(13.), Z);
outline!(FOLDER: M(2.,7.), V(5.), Q(2.,3.,4.,3.), H(9.), L(12.,5.), H(20.), Q(22.,5.,22.,7.), Z);
outline!(RIM: M(7.5,5.5), H(16.5), A(6.5,false,true,16.5,18.5), H(7.5), A(6.5,false,true,7.5,5.5), Z,
    M(7.5,8.), H(16.5), A(4.,false,true,16.5,16.), H(7.5), A(4.,false,true,7.5,8.), Z);
outline!(VOLUME: M(1.,8.), H(5.), L(12.,2.), V(22.), L(5.,16.), H(1.), Z);
outline!(INNER_WAVE: M(14.,9.), A(4.3,false,true,14.,15.), L(15.8,17.), A(7.,false,false,15.8,7.), Z);
outline!(OUTER_WAVE: M(17.,5.5), A(9.,false,true,17.,18.5), L(19.,20.5), A(11.8,false,false,19.,3.5), Z);
outline!(BELL: M(2.,17.), L(3.5,15.), V(10.), A(8.5,false,true,20.5,10.), V(15.), L(22.,17.), V(19.), H(2.), Z);
outline!(CLAPPER: M(9.5,20.5), H(14.5), A(2.5,false,true,9.5,20.5), Z);
outline!(RING: M(20.,2.), Q(23.,4.,23.8,8.), H(22.5), Q(22.,5.,19.,3.), Z);
outline!(CORNER: M(2.,2.), H(8.), V(5.), H(5.), V(8.), H(2.), Z);
outline!(UPDATE: M(10.5,3.), H(13.5), V(11.), L(17.5,7.), L(19.5,9.), L(12.,16.5), L(4.5,9.), L(6.5,7.), L(10.5,11.), Z);
outline!(GAP: M(10.5,21.), V(12.5), L(6.5,16.5), L(4.5,14.5), L(12.,7.), L(19.5,14.5), L(17.5,16.5), L(13.5,12.5), V(21.), Z);
outline!(BATTERY: M(3.,5.), H(18.), Q(20.,5.,20.,7.), V(17.), Q(20.,19.,18.,19.), H(3.), Q(1.,19.,1.,17.),
    V(7.), Q(1.,5.,3.,5.), Z, M(3.5,7.5), V(16.5), H(17.5), V(7.5), Z);
outline!(SIZE: M(3.,3.), H(12.), V(6.), H(8.), L(11.,9.), L(9.,11.), L(6.,8.), V(12.), H(3.), Z);
outline!(POINTER: M(4.,1.), L(22.,12.), L(14.5,13.), L(19.,20.), L(15.4,22.5), L(11.,15.), L(6.,21.), Z);
outline!(DROP: M(12.,1.), C(10.,4.,4.,9.,4.,14.), A(8.,true,false,20.,14.), C(20.,9.,14.,4.,12.,1.), Z,
    M(7.,14.), H(9.), Q(9.5,17.,12.,17.), V(19.), Q(7.,19.,7.,14.), Z);
outline!(PIN: M(12.,1.), A(8.,false,false,4.,9.), Q(4.,14.,12.,23.), Q(20.,14.,20.,9.), A(8.,false,false,12.,1.), Z, O(12.,9.,3.5));
outline!(LOCATION: M(1.,11.), L(22.,2.), L(13.,23.), L(10.5,13.5), Z);
outline!(LENS: M(15.,16.9), A(8.5,true,true,16.9,15.), L(22.4,20.5), L(20.5,22.4), Z);
outline!(SKY_CLIP: M(0.,0.), H(24.), V(24.), H(20.), Q(18.,15.,11.,14.), Q(8.,8.,0.,8.), Z);
outline!(MOON: M(13.,2.), A(10.,true,false,22.,14.), A(9.,false,true,13.,2.), Z);
outline!(CLOUD: M(6.,19.), A(5.,false,true,5.,9.1), A(7.,false,true,18.4,10.), A(4.5,false,true,18.,19.), Z);
outline!(BOLT: M(10.,16.), H(15.), L(13.,18.5), H(16.), L(9.,23.), L(11.,20.), H(8.), Z);
outline!(CHARGING: M(13.,1.), L(3.5,13.), Q(3.,14.,4.,14.), H(10.), L(8.,22.), Q(8.,24.,9.5,22.5), L(20.5,9.5), Q(21.,8.,19.5,8.), H(13.), L(14.5,2.), Q(15.,0.,13.,1.), Z);
