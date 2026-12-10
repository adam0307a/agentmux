//! The freemux octopus: a small pixel mascot that lives in a lane of the Activity panel.
//!
//! While idle it rests, then picks up something to do (reading, magic, coding,
//! a stroll, coffee, a nap); during a run it types on its laptop. It reacts to
//! the result, can be clicked for the next activity, and can be dragged
//! anywhere: on release it swims back home, leaving bubbles behind. It comes in
//! three sizes (`F9`, or the mouse wheel over it).

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

/// The normal size, which the other two are derived from.
pub const WIDTH: u16 = 10;
pub const HEIGHT: u16 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Size {
    Small,
    #[default]
    Normal,
    Large,
}

impl Size {
    const ALL: [Size; 3] = [Size::Small, Size::Normal, Size::Large];

    pub fn name(self) -> &'static str {
        match self {
            Size::Small => "small",
            Size::Normal => "normal",
            Size::Large => "large",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name.trim())
    }

    fn dims(self) -> (u16, u16) {
        match self {
            Size::Small => (4, 3),
            Size::Normal => (WIDTH, HEIGHT),
            Size::Large => (WIDTH * 2, HEIGHT * 2),
        }
    }

    /// Log rows that must remain above the lane for this size to be used.
    fn min_log(self) -> u16 {
        match self {
            Size::Small => 4,
            Size::Normal => 6,
            // Asked for explicitly, so it may squeeze the log harder.
            Size::Large => 3,
        }
    }

    fn fits(self, width: u16, height: u16) -> bool {
        let (w, h) = self.dims();
        width >= w + 16 && height >= h + self.min_log()
    }
}

/// Ticks (120 ms each) a happy or hurt face stays up.
const REACTION_TICKS: u8 = 25;
/// Ticks it stays surprised after being let go.
const STARTLED_TICKS: u8 = 4;
const BUBBLE_TICKS: u8 = 8;
/// Idle ticks of plain resting before each activity, and the activity's length.
const REST_TICKS: usize = 40;
const ACT_TICKS: usize = 100;
/// Columns left of the body used for props at the normal size (half when small,
/// double when large).
const PROP_WIDTH: u16 = 8;
const ACTIVITIES: [Activity; 6] = [
    Activity::Read,
    Activity::Magic,
    Activity::Code,
    Activity::Stroll,
    Activity::Coffee,
    Activity::Sleep,
];

/// Pixels of that area at the normal size.
const PROP_PIXELS: usize = PROP_WIDTH as usize * 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Activity {
    Read,
    Magic,
    Code,
    Stroll,
    Coffee,
    Sleep,
}

struct Pose {
    x: u16,
    y: u16,
    eyes: Eyes,
    arms: Arms,
    hold: Option<Hold>,
    effects: &'static [Fx],
    activity: Option<(Activity, usize)>,
}

impl Pose {
    fn new(x: u16, y: u16, eyes: Eyes, arms: Arms) -> Self {
        Self {
            x,
            y,
            eyes,
            arms,
            hold: None,
            effects: &[],
            activity: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reaction {
    Happy,
    Hurt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Eyes {
    Open,
    Blink,
    Left,
    Right,
    Wide,
    Happy,
    Hurt,
    Glasses,
    GlassesBlink,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arms {
    Rest,
    Wave,
    Droop,
    Flat,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub body: Color,
    pub ok: Color,
    pub err: Color,
    /// Background, also used to draw marks on top of the body.
    pub canvas: Color,
    pub bubble: Color,
    /// Props: books, laptop, cup.
    pub text: Color,
    pub wand: Color,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Home,
    Held {
        x: u16,
        y: u16,
        grab_dx: u16,
        grab_dy: u16,
        moved: bool,
    },
    Startled {
        x: u16,
        y: u16,
        ticks: u8,
    },
    Swimming {
        x: u16,
        y: u16,
    },
}

#[derive(Clone, Copy)]
struct Bubble {
    x: u16,
    y: u16,
    age: u8,
}

#[derive(Default)]
pub struct Mascot {
    state: State,
    /// Lane reserved for the mascot this frame; `None` when there is no room.
    lane: Option<Rect>,
    /// Region it may be dragged and swim in.
    arena: Rect,
    /// Where it was drawn last frame, for mouse hit-testing.
    shown: Option<Rect>,
    reaction: Option<(Reaction, u8)>,
    bubbles: Vec<Bubble>,
    tick: usize,
    /// Ticks spent at home with nothing happening; drives the activities.
    idle: usize,
    /// The size the user asked for.
    size: Size,
    /// The size in use: smaller when the panel cannot take the chosen one.
    drawn: Size,
    /// Activity panel size last frame.
    panel: (u16, u16),
}

/// Pixels are drawn six to a cell (Unicode sextants, 2 wide by 3 tall).
type Pixels = Vec<Vec<Px>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Px {
    #[default]
    Off,
    Body,
    /// Spectacle frames and white things it holds.
    White,
    /// The wand and the book's cover.
    Gold,
}

/// One terminal cell: a glyph with its two colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Glyph {
    ch: char,
    fg: Px,
    bg: Px,
}

/// Left halves; the octopus is symmetrical.
const HEAD: [&str; 8] = [
    ".....#####",
    "...#######",
    "..########",
    "..########",
    "..########",
    "..########",
    "..########",
    "..########",
];
/// Four arms a side, eight in all.
const ARMS_REST: [&str; 4] = ["..#.#.#.#.", ".#..#.#.#.", "#..#..#.#.", "##.##.##.."];
const ARMS_WAVE: [&str; 4] = ["..#.#.#.#.", ".#..#.#.#.", ".#.#..#.#.", "#..#.#..#."];
const ARMS_DROOP: [&str; 4] = ["..#.#.#.#."; 4];
const ARMS_FLAT: [&str; 4] = ["..#.#.#.#.", "##########", "##########", ".........."];

/// The small size is too narrow for eight arms and has four.
const SMALL_HEAD: [&str; 7] = ["..##", ".###", "####", "####", "####", "####", "####"];

/// Something held, drawn in pixels over its left side: `#` is tentacle, `w`
/// white and `y` gold. The body starts at column [`PROP_PIXELS`].
type Art = [&'static str; 12];

#[derive(Clone, Copy)]
struct Hold {
    art: &'static Art,
    /// Resting left arms taken away because they are busy holding.
    arms: usize,
}

/// A spark, a letter on the screen, a wisp of steam: cell column and row in the
/// prop area at the normal size, and the text.
type Fx = (u16, u16, &'static str);

/// Held things sit close against the body, so the tentacles stay short.
const BOOK: Art = [
    "..................",
    "..................",
    ".wwwwww.wwwwww....",
    "w.....w.w.....w...",
    "wwwwwww.wwwwwww##.",
    "w.....w.w.....w.##",
    "wwwwwww.wwwwwww...",
    "w.....w.w.....w.##",
    "wwwwwww.wwwwwww###",
    "yyyyyyyyyyyyyyy...",
    ".......yy.........",
    ".......yy.........",
];
const BOOK_TURN: Art = [
    "..................",
    "..................",
    ".wwwwww.wwwwww....",
    "w.....w.wwwwwww...",
    "wwwwwww.wwwwwww##.",
    "w.....w.wwwwwww.##",
    "wwwwwww.wwwwwww...",
    "w.....w.wwwwwww.##",
    "wwwwwww.wwwwwww###",
    "yyyyyyyyyyyyyyy...",
    ".......yy.........",
    ".......yy.........",
];
/// Held by its handle.
const MUG: Art = [
    "..................",
    "..................",
    "..................",
    "..................",
    "....wwwwwwww......",
    "....wwwwwwwwwwww..",
    "....wwwwwwww..ww..",
    "....wwwwwwww######",
    "....wwwwwwww..ww..",
    "....wwwwwwwwwwww..",
    ".....wwwwww.......",
    "..................",
];
/// The mug lifted to its face.
const SIP: Art = [
    "..................",
    "....wwwwwwww......",
    "....wwwwwwwwwwww..",
    "....wwwwwwww..ww..",
    "....wwwwwwww######",
    "....wwwwwwww..ww..",
    "....wwwwwwwwwwww..",
    ".....wwwwww.......",
    "..................",
    "..................",
    "..................",
    "..................",
];
const WAND_UP_LEFT: Art = [
    "..........y.......",
    "...........y......",
    "............y.....",
    ".............y....",
    "..............##..",
    "...............##.",
    "................##",
    "................##",
    "..................",
    "..................",
    "..................",
    "..................",
];
const WAND_FLAT: Art = [
    "..................",
    ".......yy.........",
    ".........yy.......",
    "...........yy.....",
    ".............y##..",
    "...............##.",
    "................##",
    "................##",
    "..................",
    "..................",
    "..................",
    "..................",
];
const WAND_UPRIGHT: Art = [
    "..............y...",
    "..............y...",
    "..............y...",
    "..............y...",
    "..............##..",
    "...............##.",
    "................##",
    "................##",
    "..................",
    "..................",
    "..................",
    "..................",
];
/// Typing: one tip is on the keys while the other is lifted.
const LAPTOP_LEFT: Art = [
    "..................",
    "..................",
    "..wwwwwwwwww......",
    "..ww......ww......",
    "..ww......ww...###",
    "..ww......ww..##..",
    "..ww......ww.##...",
    "..ww......ww.#..##",
    "..ww......ww.#....",
    "..wwwwwwwwwwwwwwww",
    "..wwwwwwwwwwwwwwww",
    "..................",
];
const LAPTOP_RIGHT: Art = [
    "..................",
    "..................",
    "..wwwwwwwwww......",
    "..ww......ww......",
    "..ww......ww...###",
    "..ww......ww..##..",
    "..ww......ww.##...",
    "..ww......ww....##",
    "..ww......ww...##.",
    "..wwwwwwwwwwwwwwww",
    "..wwwwwwwwwwwwwwww",
    "..................",
];

fn mirrored(half: &str) -> Vec<Px> {
    let left = half
        .chars()
        .map(|c| if c == '#' { Px::Body } else { Px::Off });
    left.clone().chain(left.rev()).collect()
}

/// Eye holes of the normal size, as offsets from each eye's top-left corner.
fn eye_holes(eyes: Eyes) -> &'static [(i8, i8)] {
    match eyes {
        Eyes::Open => &[(0, 0), (1, 0), (0, 1), (1, 1), (0, 2), (1, 2)],
        Eyes::Blink => &[(0, 1), (1, 1)],
        Eyes::Left => &[(-1, 0), (0, 0), (-1, 1), (0, 1), (-1, 2), (0, 2)],
        Eyes::Right => &[(1, 0), (2, 0), (1, 1), (2, 1), (1, 2), (2, 2)],
        Eyes::Wide => &[
            (0, -1),
            (1, -1),
            (-1, 0),
            (0, 0),
            (1, 0),
            (2, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
            (2, 1),
            (0, 2),
            (1, 2),
        ],
        Eyes::Happy => &[(0, 0), (1, 0), (-1, 1), (2, 1), (-1, 2), (2, 2)],
        Eyes::Hurt => &[(-1, 0), (2, 0), (0, 1), (1, 1), (-1, 2), (2, 2)],
        // Behind glasses: looking down at the page, or shut.
        Eyes::Glasses => &[(0, 1), (1, 1), (0, 2), (1, 2)],
        Eyes::GlassesBlink => &[(-1, 1), (0, 1), (1, 1), (2, 1)],
    }
}

fn small_eye_holes(eyes: Eyes) -> &'static [(i8, i8)] {
    match eyes {
        Eyes::Open => &[(0, 0), (0, 1)],
        Eyes::Blink => &[(0, 1)],
        Eyes::Left => &[(-1, 0), (-1, 1)],
        Eyes::Right => &[(1, 0), (1, 1)],
        Eyes::Wide => &[(-1, 0), (0, 0), (-1, 1), (0, 1)],
        Eyes::Happy => &[(0, 0), (-1, 1), (1, 1)],
        Eyes::Hurt => &[(-1, 0), (1, 0), (0, 1)],
        // The small spectacles carry their own pupils.
        Eyes::Glasses | Eyes::GlassesBlink => &[],
    }
}

fn paint(grid: &mut Pixels, x: usize, y: usize, px: Px) {
    if let Some(cell) = grid.get_mut(y).and_then(|row| row.get_mut(x)) {
        *cell = px;
    }
}

/// Cut the same eye shape out on both sides, mirroring only its position.
fn punch(grid: &mut Pixels, holes: &[(i8, i8)], left: i8, right: i8, top: i8) {
    for x0 in [left, right] {
        for &(dx, dy) in holes {
            paint(grid, (x0 + dx) as usize, (top + dy) as usize, Px::Off);
        }
    }
}

/// Round frames with a bridge and the arms running to the sides of the head.
fn put_glasses(grid: &mut Pixels) {
    for left in [3, 11] {
        for x in left + 1..left + 5 {
            paint(grid, x, 2, Px::White);
            paint(grid, x, 6, Px::White);
        }
        for y in 3..6 {
            paint(grid, left, y, Px::White);
            paint(grid, left + 5, y, Px::White);
        }
    }
    for x in [2, 9, 10, 17] {
        paint(grid, x, 3, Px::White);
    }
}

/// At this size the lenses are solid, with a hole for each pupil.
fn put_small_glasses(grid: &mut Pixels, shut: bool) {
    for left in [0, 5] {
        for y in 3..6 {
            for x in left..left + 3 {
                paint(grid, x, y, Px::White);
            }
        }
        paint(grid, left + 1, 4, if shut { Px::Body } else { Px::Off });
    }
    paint(grid, 3, 4, Px::White);
    paint(grid, 4, 4, Px::White);
}

/// Clears the first `n` arms, counting from the left edge, in one arm row.
fn free_left_arms(row: &mut [Px], n: usize) {
    let half = row.len() / 2;
    let mut at = 0;
    for _ in 0..n {
        while at < half && row[at] == Px::Off {
            at += 1;
        }
        while at < half && row[at] == Px::Body {
            row[at] = Px::Off;
            at += 1;
        }
    }
}

/// With something held, the grid grows to the left by [`PROP_PIXELS`].
fn normal_pixels(eyes: Eyes, arms: Arms, step: bool, hold: Option<Hold>) -> Pixels {
    let arms = match arms {
        Arms::Wave if step => ARMS_WAVE,
        Arms::Rest | Arms::Wave => ARMS_REST,
        Arms::Droop => ARMS_DROOP,
        Arms::Flat => ARMS_FLAT,
    };
    let mut grid: Pixels = HEAD.iter().chain(&arms).map(|r| mirrored(r)).collect();
    if matches!(eyes, Eyes::Glasses | Eyes::GlassesBlink) {
        put_glasses(&mut grid);
    }
    punch(&mut grid, eye_holes(eyes), 5, 13, 3);
    if let Some(hold) = hold {
        for row in &mut grid[HEAD.len()..] {
            free_left_arms(row, hold.arms);
        }
        for row in &mut grid {
            row.splice(0..0, [Px::Off; PROP_PIXELS]);
        }
        for (y, line) in hold.art.iter().enumerate() {
            for (x, c) in line.chars().enumerate() {
                let px = match c {
                    '#' => Px::Body,
                    'w' => Px::White,
                    'y' => Px::Gold,
                    _ => continue,
                };
                paint(&mut grid, x, y, px);
            }
        }
    }
    grid
}

fn small_pixels(eyes: Eyes, arms: Arms, step: bool) -> Pixels {
    let arms = match arms {
        Arms::Wave if step => [".###", ".#.#"],
        Arms::Rest | Arms::Wave => ["##.#", "#..#"],
        Arms::Droop => [".#.#", ".#.#"],
        Arms::Flat => ["####", "...."],
    };
    let mut grid: Pixels = SMALL_HEAD
        .iter()
        .chain(&arms)
        .map(|r| mirrored(r))
        .collect();
    if matches!(eyes, Eyes::Glasses | Eyes::GlassesBlink) {
        put_small_glasses(&mut grid, eyes == Eyes::GlassesBlink);
    }
    punch(&mut grid, small_eye_holes(eyes), 2, 5, 3);
    grid
}

/// Scale2x: doubles pixel art while rounding off its diagonals.
fn scale2x(src: &Pixels) -> Pixels {
    let (h, w) = (src.len(), src.first().map_or(0, Vec::len));
    let at = |x: isize, y: isize| {
        src[y.clamp(0, h as isize - 1) as usize][x.clamp(0, w as isize - 1) as usize]
    };
    let mut out = vec![vec![Px::Off; w * 2]; h * 2];
    for y in 0..h {
        for x in 0..w {
            let (ix, iy) = (x as isize, y as isize);
            let p = src[y][x];
            let (a, b, c, d) = (
                at(ix, iy - 1),
                at(ix + 1, iy),
                at(ix - 1, iy),
                at(ix, iy + 1),
            );
            let pick = |first: Px, second: Px, o1: Px, o2: Px| {
                if first == second && first != o1 && second != o2 {
                    first
                } else {
                    p
                }
            };
            out[y * 2][x * 2] = pick(c, a, d, b);
            out[y * 2][x * 2 + 1] = pick(a, b, c, d);
            out[y * 2 + 1][x * 2] = pick(d, c, b, a);
            out[y * 2 + 1][x * 2 + 1] = pick(b, d, a, c);
        }
    }
    out
}

/// The character showing a 2x3 block; `bits` run left to right, top to bottom.
fn sextant(bits: u32) -> char {
    match bits {
        0 => ' ',
        21 => '▌',
        42 => '▐',
        63 => '█',
        // The block skips the two patterns that already exist as half blocks.
        n => char::from_u32(0x1FB00 + n - 1 - u32::from(n > 21) - u32::from(n > 42)).unwrap_or(' '),
    }
}

/// A terminal cell holds only two colours: the thin things (white, gold) keep
/// the foreground, and the other colour is whichever covers most of the rest.
fn glyph(pixels: [Px; 6]) -> Glyph {
    let count = |px| pixels.iter().filter(|p| **p == px).count();
    let fg = [Px::White, Px::Gold]
        .into_iter()
        .find(|px| count(*px) > 0)
        .unwrap_or(Px::Body);
    let mut bg = Px::Off;
    for px in [Px::Gold, Px::White, Px::Body] {
        if px != fg && count(px) > 0 && count(px) >= count(bg) {
            bg = px;
        }
    }
    let bits = (0..6).fold(0, |bits, i| bits | (u32::from(pixels[i] == fg) << i));
    Glyph {
        ch: sextant(bits),
        fg,
        bg,
    }
}

fn pack(grid: &Pixels) -> Vec<Vec<Glyph>> {
    grid.chunks(3)
        .map(|rows| {
            (0..rows[0].len())
                .step_by(2)
                .map(|x| {
                    glyph(std::array::from_fn(|i| {
                        rows.get(i / 2).map_or(Px::Off, |row| row[x + i % 2])
                    }))
                })
                .collect()
        })
        .collect()
}

/// The small size holds nothing: its props are plain text.
fn sprite_pixels(size: Size, eyes: Eyes, arms: Arms, step: bool, hold: Option<Hold>) -> Pixels {
    match size {
        Size::Small => small_pixels(eyes, arms, step),
        Size::Normal => normal_pixels(eyes, arms, step, hold),
        Size::Large => scale2x(&normal_pixels(eyes, arms, step, hold)),
    }
}

/// The octopus itself, one list of cells per row.
fn body_rows(size: Size, eyes: Eyes, arms: Arms, step: bool) -> Vec<Vec<Glyph>> {
    pack(&sprite_pixels(size, eyes, arms, step, None))
}

/// The first `reach` columns are what it holds out to the left of its body.
fn draw_body(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    rows: &[Vec<Glyph>],
    reach: u16,
    color: Color,
    colors: Palette,
) {
    let paint = |px| match px {
        Px::Off => colors.canvas,
        Px::Body => color,
        Px::White => colors.text,
        Px::Gold => colors.wand,
    };
    for (row, line) in rows.iter().enumerate() {
        for (col, glyph) in line.iter().enumerate() {
            if let Some(cell) = buf.cell_mut((x + col as u16, y + row as u16)) {
                // Out there only the item itself is drawn, and never over text.
                let empty = glyph.ch == ' ' && glyph.bg == Px::Off;
                if (col as u16) < reach && (empty || cell.symbol() != " ") {
                    continue;
                }
                let style = Style::default().fg(paint(glyph.fg)).bg(paint(glyph.bg));
                cell.set_char(glyph.ch).set_style(style);
            }
        }
    }
}

/// Props for the small size: the same activities, boiled down to 4 columns.
fn small_props(activity: Activity, t: usize) -> [&'static str; 3] {
    let beat = (t / 6).is_multiple_of(2);
    match activity {
        Activity::Read => ["    ", " ▗▄ ", " ▐≡▌"],
        Activity::Magic if beat => [" ✦  ", "  ╲ ", "   ╲"],
        Activity::Magic => ["· ✧ ", " *╲ ", "   ╲"],
        Activity::Code => ["    ", " ▛▜ ", "▀▀▀▀"],
        Activity::Coffee if beat => [" ~  ", " ▐▌╮", " ▀▀ "],
        Activity::Coffee => ["  ~ ", " ▐▌╮", " ▀▀ "],
        Activity::Sleep if beat => ["    ", "  z ", "    "],
        Activity::Sleep => [" Z  ", "   z", "    "],
        Activity::Stroll => ["    "; 3],
    }
}

/// What it is up to after `idle` ticks, and how far into that it is.
fn activity_at(idle: usize) -> Option<(Activity, usize)> {
    let cycle = REST_TICKS + ACT_TICKS;
    let t = (idle % cycle).checked_sub(REST_TICKS)?;
    Some((ACTIVITIES[(idle / cycle) % ACTIVITIES.len()], t))
}

/// The pose for an activity, `t` ticks into it, standing at home.
fn scene(activity: Activity, t: usize, x: u16, y: u16) -> Pose {
    let step = t % 4 < 2;
    let mut pose = Pose {
        activity: Some((activity, t)),
        ..Pose::new(x, y, Eyes::Open, Arms::Rest)
    };
    let hold = |art, arms| Some(Hold { art, arms });
    match activity {
        Activity::Read => {
            pose.eyes = if t % 23 < 2 {
                Eyes::GlassesBlink
            } else {
                Eyes::Glasses
            };
            let book = if t % 25 >= 21 { &BOOK_TURN } else { &BOOK };
            pose.hold = hold(book, 2);
        }
        Activity::Magic => {
            // Left, flat, left again, upright: a wave of the wand.
            let (wand, effects): (&Art, &[Fx]) = match (t / 6) % 4 {
                0 => (&WAND_UP_LEFT, &[(4, 0, "✦")]),
                1 => (&WAND_FLAT, &[(2, 0, "✦"), (0, 0, "·"), (1, 1, "*")]),
                2 => (
                    &WAND_UP_LEFT,
                    &[(4, 0, "✧"), (2, 0, "*"), (3, 1, "·"), (7, 0, "✦")],
                ),
                _ => (
                    &WAND_UPRIGHT,
                    &[(6, 0, "✦"), (4, 0, "·"), (2, 0, "✧"), (3, 1, "*")],
                ),
            };
            if (t / 6) % 4 >= 2 {
                pose.eyes = Eyes::Happy;
            }
            pose.hold = hold(wand, 1);
            pose.effects = effects;
        }
        Activity::Code => {
            pose.eyes = Eyes::Left;
            pose.arms = Arms::Wave;
            let laptop = if (t / 2).is_multiple_of(2) {
                &LAPTOP_LEFT
            } else {
                &LAPTOP_RIGHT
            };
            pose.hold = hold(laptop, 2);
            pose.effects = match (t / 6) % 5 {
                0 => &[(2, 1, ">_")],
                1 => &[(2, 1, "fn_")],
                2 => &[(2, 1, "fn"), (2, 2, "{_")],
                3 => &[(2, 1, "fn"), (2, 2, "{ }")],
                _ => &[(2, 1, "=>"), (2, 2, "ok")],
            };
        }
        Activity::Stroll => {
            // Out for a third, look around, come back.
            let offset = match t {
                0..=31 => t / 2,
                32..=67 => 16,
                _ => ACT_TICKS.saturating_sub(t) / 2,
            };
            pose.x = x.saturating_sub(offset as u16);
            pose.eyes = match t {
                0..=31 => Eyes::Left,
                32..=49 => Eyes::Open,
                50..=57 => Eyes::Left,
                58..=67 => Eyes::Right,
                _ => Eyes::Right,
            };
            if !(32..=67).contains(&t) && step {
                pose.arms = Arms::Wave;
            }
        }
        Activity::Coffee => {
            if t % 34 >= 26 {
                pose.eyes = Eyes::Happy;
                pose.hold = hold(&SIP, 1);
            } else {
                pose.hold = hold(&MUG, 1);
                pose.effects = if (t / 4).is_multiple_of(2) {
                    &[(2, 0, "~"), (4, 0, "~")]
                } else {
                    &[(3, 0, "~"), (5, 0, "~")]
                };
            }
        }
        Activity::Sleep => {
            pose.eyes = Eyes::Blink;
            pose.effects = match (t / 6) % 3 {
                0 => &[(6, 2, "z")],
                1 => &[(5, 1, "Z"), (7, 2, "z")],
                _ => &[(4, 0, "Z"), (6, 1, "z")],
            };
        }
    }
    pose
}

fn towards(from: u16, to: u16, step: u16) -> u16 {
    if from < to {
        from.saturating_add(step).min(to)
    } else {
        from.saturating_sub(step).max(to)
    }
}

impl Mascot {
    pub fn react(&mut self, reaction: Reaction) {
        self.reaction = Some((reaction, REACTION_TICKS));
    }

    /// Called by the layout each frame with the lane it may rest in.
    pub fn place(&mut self, lane: Option<Rect>) {
        let (w, h) = self.drawn.dims();
        self.lane = lane.filter(|l| l.width >= w && l.height >= h);
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn set_size(&mut self, size: Size) {
        self.size = size;
        self.drawn = size;
    }

    /// Next size round the cycle.
    pub fn cycle_size(&mut self) {
        let next = match self.size {
            Size::Small => Size::Normal,
            Size::Normal => Size::Large,
            Size::Large => Size::Small,
        };
        self.set_size(next);
    }

    /// One size up or down, stopping at the ends.
    pub fn step_size(&mut self, bigger: bool) {
        let at = Size::ALL.iter().position(|s| *s == self.size).unwrap_or(1);
        let at = if bigger {
            (at + 1).min(Size::ALL.len() - 1)
        } else {
            at.saturating_sub(1)
        };
        self.set_size(Size::ALL[at]);
    }

    /// True when the chosen size has room in the panel as last drawn.
    pub fn size_fits(&self) -> bool {
        self.panel == (0, 0) || self.size.fits(self.panel.0, self.panel.1)
    }

    /// Pick the size that fits a panel of this size; returns the lane height.
    pub fn fit(&mut self, width: u16, height: u16) -> Option<u16> {
        self.panel = (width, height);
        let drawn = Size::ALL
            .into_iter()
            .rev()
            .find(|s| *s <= self.size && s.fits(width, height))?;
        self.drawn = drawn;
        Some(drawn.dims().1)
    }

    pub fn contains(&self, col: u16, row: u16) -> bool {
        self.shown
            .is_some_and(|r| col >= r.x && col < r.right() && row >= r.y && row < r.bottom())
    }

    /// Forget last frame's position (the mascot is not on screen right now).
    pub fn hide(&mut self) {
        self.shown = None;
        self.lane = None;
    }

    fn home(&self) -> Option<(u16, u16)> {
        let lane = self.lane?;
        let (w, _) = self.drawn.dims();
        Some((lane.right().saturating_sub(w + 1).max(lane.x), lane.y))
    }

    fn clamp(&self, x: u16, y: u16) -> (u16, u16) {
        let a = self.arena;
        let (w, h) = self.drawn.dims();
        let max_x = a.right().saturating_sub(w).max(a.x);
        let max_y = a.bottom().saturating_sub(h).max(a.y);
        (x.clamp(a.x, max_x), y.clamp(a.y, max_y))
    }

    /// Mouse button pressed. True when it landed on the mascot.
    pub fn grab(&mut self, col: u16, row: u16) -> bool {
        let Some(r) = self.shown.filter(|_| self.contains(col, row)) else {
            return false;
        };
        self.state = State::Held {
            x: r.x,
            y: r.y,
            grab_dx: col - r.x,
            grab_dy: row - r.y,
            moved: false,
        };
        true
    }

    /// True while it is being carried (the drag belongs to the mascot).
    pub fn drag_to(&mut self, col: u16, row: u16) -> bool {
        let State::Held {
            x: old_x,
            y: old_y,
            grab_dx,
            grab_dy,
            moved,
        } = self.state
        else {
            return false;
        };
        let (x, y) = self.clamp(col.saturating_sub(grab_dx), row.saturating_sub(grab_dy));
        self.state = State::Held {
            x,
            y,
            grab_dx,
            grab_dy,
            moved: moved || (x, y) != (old_x, old_y),
        };
        true
    }

    /// True when it was being carried.
    pub fn release(&mut self) -> bool {
        let State::Held { x, y, moved, .. } = self.state else {
            return false;
        };
        // A plain click at home asks for something else to do.
        if !moved && self.shown.is_some_and(|r| self.home() == Some((r.x, r.y))) {
            self.state = State::Home;
            self.next_activity();
            return true;
        }
        self.state = State::Startled {
            x,
            y,
            ticks: STARTLED_TICKS,
        };
        true
    }

    fn next_activity(&mut self) {
        let cycle = REST_TICKS + ACT_TICKS;
        let current = self.idle / cycle;
        let next = if activity_at(self.idle).is_some() {
            current + 1
        } else {
            current
        };
        self.idle = next * cycle + REST_TICKS;
        self.reaction = None;
    }

    pub fn on_tick(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        if self.state == State::Home && self.reaction.is_none() {
            self.idle = self.idle.wrapping_add(1);
        }
        if let Some((reaction, left)) = self.reaction {
            self.reaction = left.checked_sub(1).map(|l| (reaction, l));
        }
        let rise = self.tick.is_multiple_of(2);
        for b in &mut self.bubbles {
            b.age += 1;
            if rise {
                b.y = b.y.saturating_sub(1);
            }
        }
        self.bubbles.retain(|b| b.age < BUBBLE_TICKS);

        match self.state {
            State::Startled { x, y, ticks } => {
                self.state = match ticks.checked_sub(1) {
                    Some(ticks) => State::Startled { x, y, ticks },
                    None => State::Swimming { x, y },
                };
            }
            State::Swimming { x, y } => {
                let Some((hx, hy)) = self.home() else {
                    self.state = State::Home;
                    return;
                };
                let (nx, ny) = (towards(x, hx, 2), towards(y, hy, 1));
                if (nx, ny) == (hx, hy) {
                    self.state = State::Home;
                    self.react(Reaction::Happy);
                    return;
                }
                if rise {
                    // Trail behind: on the side it is moving away from.
                    let bx = if hx >= x {
                        x
                    } else {
                        x + self.drawn.dims().0 - 1
                    };
                    self.bubbles.push(Bubble {
                        x: bx,
                        y: y + 1,
                        age: 0,
                    });
                }
                self.state = State::Swimming { x: nx, y: ny };
            }
            State::Home | State::Held { .. } => {}
        }
    }

    /// Position, face and props for this frame.
    fn pose(&self, working: bool) -> Option<Pose> {
        match self.state {
            State::Held { x, y, .. } | State::Startled { x, y, .. } => {
                Some(Pose::new(x, y, Eyes::Wide, Arms::Droop))
            }
            State::Swimming { x, y } => {
                let (hx, _) = self.home()?;
                let eyes = if hx >= x { Eyes::Right } else { Eyes::Left };
                Some(Pose::new(x, y, eyes, Arms::Wave))
            }
            State::Home => {
                let (hx, hy) = self.home()?;
                Some(match self.reaction {
                    Some((Reaction::Happy, _)) => Pose::new(hx, hy, Eyes::Happy, Arms::Rest),
                    Some((Reaction::Hurt, _)) => Pose::new(hx, hy, Eyes::Hurt, Arms::Flat),
                    // Busy with a run: mostly the laptop, now and then a spell.
                    None if working => {
                        let spell = (self.tick / ACT_TICKS) % 3 == 2;
                        let activity = if spell {
                            Activity::Magic
                        } else {
                            Activity::Code
                        };
                        let mut pose = scene(activity, self.tick % ACT_TICKS, hx, hy);
                        pose.arms = Arms::Wave;
                        pose
                    }
                    None => match activity_at(self.idle) {
                        Some((activity, t)) => {
                            let mut pose = scene(activity, t, hx, hy);
                            pose.x = pose.x.max(self.lane.map_or(0, |l| l.x));
                            pose
                        }
                        None if self.tick % 33 < 2 => Pose::new(hx, hy, Eyes::Blink, Arms::Rest),
                        None => Pose::new(hx, hy, Eyes::Open, Arms::Rest),
                    },
                })
            }
        }
    }

    pub fn render(&mut self, buf: &mut Buffer, arena: Rect, working: bool, colors: Palette) {
        self.arena = arena.intersection(buf.area);
        self.shown = None;
        if working {
            self.idle = 0;
        }
        let (width, height) = self.drawn.dims();
        if self.arena.width < width || self.arena.height < height {
            return;
        }

        // Bubbles never cover text.
        for b in &self.bubbles {
            if let Some(cell) = buf.cell_mut((b.x, b.y))
                && cell.symbol() == " "
            {
                let symbol = match b.age {
                    0..=2 => ".",
                    3..=5 => "o",
                    _ => "°",
                };
                cell.set_symbol(symbol).set_fg(colors.bubble);
            }
        }

        let Some(pose) = self.pose(working) else {
            return;
        };
        let (x, y) = self.clamp(pose.x, pose.y);
        let step = self.tick % 4 < 2;

        // Items and effects only fit when the lane has room left of the body.
        let prop_width = match self.drawn {
            Size::Small => PROP_WIDTH / 2,
            Size::Normal => PROP_WIDTH,
            Size::Large => PROP_WIDTH * 2,
        };
        let room = self.lane.is_some_and(|lane| x >= lane.x + prop_width);
        let hold = pose.hold.filter(|_| room && self.drawn != Size::Small);

        let color = match pose.eyes {
            Eyes::Happy => colors.ok,
            Eyes::Hurt => colors.err,
            _ => colors.body,
        };
        let rows = pack(&sprite_pixels(self.drawn, pose.eyes, pose.arms, step, hold));
        let reach = if hold.is_some() { prop_width } else { 0 };
        draw_body(buf, x - reach, y, &rows, reach, color, colors);

        if room {
            let at = x - prop_width;
            match self.drawn {
                Size::Small => {
                    if let Some((activity, t)) = pose.activity {
                        draw_props(buf, at, y, &small_props(activity, t), colors);
                    }
                }
                Size::Normal => draw_effects(buf, at, y, pose.effects, false, colors),
                Size::Large => draw_effects(buf, at, y, pose.effects, true, colors),
            }
        }
        self.shown = Some(Rect::new(x, y, width, height));
    }
}

/// Text drifting around the scene, on blank cells only. `doubled` places it in
/// the large size's scene.
fn draw_effects(buf: &mut Buffer, x: u16, y: u16, effects: &[Fx], doubled: bool, colors: Palette) {
    for &(col, row, text) in effects {
        let (col, row) = if doubled {
            (col * 2 + 1, row * 2 + 1)
        } else {
            (col, row)
        };
        for (i, ch) in text.chars().enumerate() {
            if let Some(cell) = buf.cell_mut((x + col + i as u16, y + row))
                && ch != ' '
                && cell.symbol() == " "
            {
                cell.set_char(ch)
                    .set_fg(colors.bubble)
                    .set_bg(colors.canvas);
            }
        }
    }
}

fn draw_props(buf: &mut Buffer, x: u16, y: u16, props: &[&str], colors: Palette) {
    for (row, line) in props.iter().enumerate() {
        for (col, ch) in line.chars().enumerate() {
            if ch == ' ' {
                continue;
            }
            let color = match ch {
                '✦' | '✧' | '*' | '·' | 'z' | 'Z' | '~' => colors.bubble,
                '╲' | '╱' => colors.wand,
                _ => colors.text,
            };
            if let Some(cell) = buf.cell_mut((x + col as u16, y + row as u16))
                && cell.symbol() == " "
            {
                cell.set_char(ch).set_fg(color).set_bg(colors.canvas);
            }
        }
    }
}

/// A still portrait (used next to the big logo).
pub fn draw_portrait(buf: &mut Buffer, x: u16, y: u16, colors: Palette) {
    let rows = body_rows(Size::Normal, Eyes::Open, Arms::Rest, false);
    draw_body(buf, x, y, &rows, 0, colors.body, colors);
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARENA: Rect = Rect::new(0, 0, 80, 30);
    const LANE: Rect = Rect::new(40, 20, 38, 4);

    fn colors() -> Palette {
        Palette {
            body: Color::Magenta,
            ok: Color::Green,
            err: Color::Red,
            canvas: Color::Black,
            bubble: Color::Cyan,
            text: Color::White,
            wand: Color::Yellow,
        }
    }

    fn draw(m: &mut Mascot, working: bool) -> Buffer {
        let mut buf = Buffer::empty(ARENA);
        m.place(Some(LANE));
        m.render(&mut buf, ARENA, working, colors());
        buf
    }

    #[test]
    fn sextants_cover_every_pattern_once() {
        let all: std::collections::HashSet<char> = (0..64).map(sextant).collect();
        assert_eq!(all.len(), 64);
        assert_eq!(sextant(1), '\u{1FB00}');
        assert_eq!(sextant(62), '\u{1FB3B}');
    }

    #[test]
    fn every_face_is_distinct() {
        let eyes = [
            Eyes::Open,
            Eyes::Blink,
            Eyes::Left,
            Eyes::Right,
            Eyes::Wide,
            Eyes::Happy,
            Eyes::Hurt,
            Eyes::Glasses,
        ];
        for size in [Size::Normal, Size::Large] {
            let faces: std::collections::HashSet<_> = eyes
                .iter()
                .map(|e| body_rows(size, *e, Arms::Rest, false))
                .collect();
            assert_eq!(faces.len(), eyes.len(), "{size:?}");
        }
    }

    #[test]
    fn there_are_eight_arms() {
        for arms in [ARMS_REST, ARMS_WAVE, ARMS_DROOP] {
            let row = mirrored(arms[1]);
            let runs = row.split(|px| *px == Px::Off).filter(|run| !run.is_empty());
            assert_eq!(runs.count(), 8, "{}", arms[1]);
        }
    }

    #[test]
    fn glasses_are_drawn_in_their_own_colour() {
        for size in Size::ALL {
            let framed = |eyes| {
                body_rows(size, eyes, Arms::Rest, false)
                    .iter()
                    .flatten()
                    .any(|g| g.fg == Px::White)
            };
            assert!(framed(Eyes::Glasses), "{size:?}");
            assert!(!framed(Eyes::Open), "{size:?}");
        }
    }

    #[test]
    fn rests_at_the_right_end_of_its_lane() {
        let mut m = Mascot::default();
        m.on_tick();
        m.on_tick();
        draw(&mut m, false);
        assert_eq!(
            m.shown,
            Some(Rect::new(LANE.right() - WIDTH - 1, 20, WIDTH, HEIGHT))
        );
    }

    #[test]
    fn hidden_without_a_lane() {
        let mut m = Mascot::default();
        let mut buf = Buffer::empty(ARENA);
        m.place(Some(Rect::new(0, 0, 5, 4)));
        m.render(&mut buf, ARENA, false, colors());
        assert_eq!(m.shown, None);
        assert_eq!(buf, Buffer::empty(ARENA));
    }

    #[test]
    fn dragged_then_swims_home_leaving_bubbles() {
        let mut m = Mascot::default();
        draw(&mut m, false);
        let at = m.shown.unwrap();
        assert!(!m.grab(0, 0), "a click elsewhere is not ours");
        assert!(m.grab(at.x + 2, at.y + 1));
        assert!(m.drag_to(5, 3));
        draw(&mut m, false);
        assert_eq!(m.shown, Some(Rect::new(3, 2, WIDTH, HEIGHT)));
        assert!(m.release());

        let mut bubbled = false;
        for _ in 0..100 {
            m.on_tick();
            draw(&mut m, false);
            bubbled |= !m.bubbles.is_empty();
            if m.state == State::Home {
                break;
            }
        }
        assert!(bubbled);
        assert_eq!(m.state, State::Home);
        assert_eq!(m.reaction.map(|r| r.0), Some(Reaction::Happy));
    }

    #[test]
    fn drag_stays_inside_the_arena() {
        let mut m = Mascot::default();
        draw(&mut m, false);
        let at = m.shown.unwrap();
        assert!(m.grab(at.x, at.y));
        m.drag_to(500, 500);
        draw(&mut m, false);
        assert_eq!(
            m.shown,
            Some(Rect::new(80 - WIDTH, 30 - HEIGHT, WIDTH, HEIGHT))
        );
    }

    #[test]
    fn reaction_wears_off() {
        let mut m = Mascot::default();
        m.react(Reaction::Hurt);
        assert_eq!(m.pose_after_place(false).eyes, Eyes::Hurt);
        for _ in 0..=REACTION_TICKS {
            m.on_tick();
        }
        assert_eq!(m.reaction, None);
    }

    #[test]
    fn waves_while_working() {
        let mut m = Mascot::default();
        assert_eq!(m.pose_after_place(true).arms, Arms::Wave);
    }

    #[test]
    fn every_activity_scene_fits() {
        for activity in ACTIVITIES {
            for t in 0..ACT_TICKS {
                let pose = scene(activity, t, 60, 0);
                if let Some(hold) = pose.hold {
                    for line in hold.art {
                        assert!(line.len() <= PROP_PIXELS + 2 * WIDTH as usize, "{line}");
                        assert!(line.chars().all(|c| ".#wy".contains(c)), "{line}");
                    }
                }
                for &(col, row, text) in pose.effects {
                    assert!(row < HEIGHT, "{text}");
                    assert!(col + text.chars().count() as u16 <= PROP_WIDTH, "{text}");
                }
            }
        }
    }

    /// Body pixels that cannot be reached from the top of the head.
    fn loose_pixels(grid: &Pixels) -> usize {
        let top = grid[0].iter().rposition(|px| *px == Px::Body).unwrap();
        let mut seen = std::collections::HashSet::new();
        let mut todo = vec![(top, 0)];
        while let Some((x, y)) = todo.pop() {
            if grid.get(y).and_then(|row| row.get(x)) != Some(&Px::Body) || !seen.insert((x, y)) {
                continue;
            }
            for dx in [x.wrapping_sub(1), x, x + 1] {
                for dy in [y.wrapping_sub(1), y, y + 1] {
                    todo.push((dx, dy));
                }
            }
        }
        grid.iter().flatten().filter(|px| **px == Px::Body).count() - seen.len()
    }

    #[test]
    fn holding_tentacles_stay_attached() {
        for activity in ACTIVITIES {
            for t in 0..ACT_TICKS {
                let pose = scene(activity, t, 60, 0);
                if pose.hold.is_none() {
                    continue;
                }
                // Spectacles split the head's pixels, so look without them.
                for size in [Size::Normal, Size::Large] {
                    for step in [false, true] {
                        let grid = sprite_pixels(size, Eyes::Open, pose.arms, step, pose.hold);
                        assert_eq!(loose_pixels(&grid), 0, "{activity:?} {t} {size:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn only_the_left_arms_are_busy_holding() {
        let free = normal_pixels(Eyes::Open, Arms::Rest, false, None);
        let hold = Hold { art: &MUG, arms: 1 };
        let busy = normal_pixels(Eyes::Open, Arms::Rest, false, Some(hold));
        for (free, busy) in free.iter().zip(&busy) {
            let half = free.len() / 2;
            assert_eq!(free[half..], busy[PROP_PIXELS + half..]);
        }
    }

    #[test]
    fn nothing_is_held_without_room_beside_it() {
        let narrow = Rect::new(60, 20, 14, 4);
        let mut m = Mascot {
            idle: REST_TICKS + ACT_TICKS + REST_TICKS, // the wand
            ..Mascot::default()
        };
        let mut buf = Buffer::empty(ARENA);
        m.place(Some(narrow));
        m.render(&mut buf, ARENA, false, colors());
        let at = m.shown.unwrap();
        for y in at.top()..at.bottom() {
            for x in narrow.x..at.x {
                assert_eq!(buf[(x, y)].symbol(), " ");
            }
        }
    }

    #[test]
    fn rests_then_works_through_the_activities() {
        assert_eq!(activity_at(0), None);
        for (i, activity) in ACTIVITIES.iter().enumerate() {
            let start = i * (REST_TICKS + ACT_TICKS) + REST_TICKS;
            assert_eq!(activity_at(start), Some((*activity, 0)));
        }
    }

    #[test]
    fn stroll_leaves_home_and_returns() {
        assert_eq!(scene(Activity::Stroll, 0, 60, 0).x, 60);
        assert_eq!(scene(Activity::Stroll, 40, 60, 0).x, 44);
        assert_eq!(scene(Activity::Stroll, ACT_TICKS - 1, 60, 0).x, 60);
    }

    #[test]
    fn click_starts_the_next_activity_and_shows_its_props() {
        let mut m = Mascot::default();
        for expected in [Activity::Read, Activity::Magic] {
            draw(&mut m, false);
            let at = m.shown.unwrap();
            assert!(m.grab(at.x, at.y));
            assert!(m.release());
            assert_eq!(activity_at(m.idle), Some((expected, 0)));
        }
        let buf = draw(&mut m, false);
        let at = m.shown.unwrap();
        assert_eq!(buf[(at.x - PROP_WIDTH + 4, at.y)].symbol(), "✦");
    }

    #[test]
    fn every_size_draws_a_full_rectangle() {
        let eyes = [Eyes::Open, Eyes::Glasses, Eyes::Happy, Eyes::Wide];
        for size in Size::ALL {
            let (w, h) = size.dims();
            for e in eyes {
                for a in [Arms::Rest, Arms::Wave, Arms::Droop, Arms::Flat] {
                    let rows = body_rows(size, e, a, true);
                    assert_eq!(rows.len(), h as usize);
                    for row in rows {
                        assert_eq!(row.len(), w as usize, "{size:?}");
                    }
                }
            }
        }
        for activity in ACTIVITIES {
            for t in 0..ACT_TICKS {
                for row in small_props(activity, t) {
                    assert_eq!(row.chars().count(), 4, "{row}");
                }
            }
        }
    }

    #[test]
    fn size_cycles_and_falls_back_when_the_panel_is_short() {
        let mut m = Mascot::default();
        assert_eq!(m.fit(60, 14), Some(4));
        m.cycle_size();
        assert_eq!((m.size(), m.fit(60, 14)), (Size::Large, Some(8)));
        assert!(m.size_fits());
        assert_eq!(m.fit(60, 10), Some(4), "no room for large");
        assert!(!m.size_fits());
        assert_eq!(m.size(), Size::Large, "the choice is kept");
        m.cycle_size();
        assert_eq!((m.size(), m.fit(60, 7)), (Size::Small, Some(3)));
        m.step_size(false);
        assert_eq!(m.size(), Size::Small);
        assert_eq!(m.fit(60, 6), None);
    }

    #[test]
    fn size_names_roundtrip() {
        for size in Size::ALL {
            assert_eq!(Size::from_name(&format!("{}\n", size.name())), Some(size));
        }
    }

    impl Mascot {
        fn pose_after_place(&mut self, working: bool) -> Pose {
            self.place(Some(LANE));
            self.pose(working).unwrap()
        }
    }
}
