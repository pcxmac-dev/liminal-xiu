//! The symbols in the upper-left corner and the window's controls (0.22.7; the symbols 2026-12-06).
//! The user, 2026-12-03: "also make a second dot green, and it enables and disables the window
//! controls that look exactly like windows 11 minimize, maximize and close", then "same spacing and
//! look"; 2026-12-06: "change the dots on the corner of the terminal to symbols about the same size,
//! same effect, same deal, first one (left to right) is circle, triangle, square then X", coloured
//! "RGBY" in that order.
//!
//! - Four symbols on one row ([`Symbol`]), each in the 12 px box the dots had, their centres 20 px
//!   apart (macOS's spacing for 12 px buttons with an 8 px gap): at 14, 34, 54 and 74 across, 14
//!   down. Each is drawn as the red circle is (xiu-render's `toggle`): coloured while it is on, the
//!   same grey while it is off. The circle (red) shows or hides the shell's text
//!   ([`crate::overlay`]); the triangle (green, the green dot until 2026-12-06) shows or hides the
//!   window's controls, hidden at start ([`SHOWN_AT_START`]); the square (blue) and the X (yellow)
//!   have no job yet: a click or a tap lights them or greys them and does nothing else. Their
//!   targets meet at the midpoints between neighbouring centres ([`SPLITS_X_PX`]) and never
//!   overlap.
//! - The controls are Windows 11's caption buttons, which Xiu draws itself (its window has no OS
//!   title bar): minimise, maximise (restore while maximised or full screen) and close, each
//!   46 x 32 px, flush in the top-right corner ([`button`]), a 10 x 10 px glyph of 1 px strokes
//!   centred in each ([`glyph`]). Natively they minimise, maximise or restore, and close (through
//!   Xiu's own clean exit). In a browser maximise switches full screen on and off, and minimise and
//!   close are drawn disabled and do nothing ([`Host::enabled`]); so is maximise where the page may
//!   not go full screen (an iframe not allowed it, a phone's browser without it:
//!   [`Layout::maximise`]).
//! - Natively the window has no OS frame: it is moved by dragging its top strip outside the symbols
//!   and the buttons ([`Zone::Drag`], a double click there maximises or restores, as Windows does:
//!   two presses close together on the screen, the window's own move counted,
//!   [`Pointer::window_at`]), and resized from a border a few pixels wide along its edges
//!   ([`Zone::Resize`], none while it is maximised), with the OS's sizing cursors.
//!
//! Everything here is plain Rust, the same natively and in a browser, and tested without either:
//! where each part is at a surface's size and scale ([`Layout`]), which part a point is on
//! ([`Layout::zone`]), and what the pointer (a mouse, a pen, a finger) does ([`Pointer`]): the
//! action for the window to take, the cursor to show, and how each button looks ([`Chrome`], what
//! xiu-render draws). Sizes are logical pixels at scale 1 (CSS pixels in a browser); every place
//! is in physical pixels. The keyboard does nothing new: there is no shortcut for the controls, the
//! square or the X.

use crate::overlay::{self, Circle, scale_of};

/// Whether the controls are shown when Xiu starts (the user, 2026-12-03: hidden by default; the
/// green dot starts grey). The state is per window or page, not kept for the next run.
pub const SHOWN_AT_START: bool = false;

/// The space between two neighbouring symbols' centres at scale 1: macOS's centre-to-centre
/// spacing for 12 px buttons with an 8 px gap.
pub const SYMBOL_SPACING_PX: f64 = 20.0;

/// How far the triangle's centre (the green dot's until 2026-12-06) is from the surface's left edge
/// at scale 1: 20 px right of the circle's (14 since 0.22.8). Its box (12 px), its row (14 from the
/// top) and its target's side are the circle's.
pub const GREEN_CENTRE_X_PX: f64 = overlay::CENTRE_X_PX + SYMBOL_SPACING_PX;

/// How far the square's centre is from the surface's left edge at scale 1: 20 px right of the
/// triangle's.
pub const SQUARE_CENTRE_X_PX: f64 = GREEN_CENTRE_X_PX + SYMBOL_SPACING_PX;

/// How far the X's centre is from the surface's left edge at scale 1: 20 px right of the square's.
pub const CROSS_CENTRE_X_PX: f64 = SQUARE_CENTRE_X_PX + SYMBOL_SPACING_PX;

/// Where one symbol's target ends and the next one's begins at scale 1, left to right: halfway
/// between their centres (24, 44 and 64), so no two targets overlap and a click between two goes
/// to the nearer. The first is [`overlay::SPLIT_X_PX`].
pub const SPLITS_X_PX: [f64; 3] = [
    overlay::SPLIT_X_PX,
    (GREEN_CENTRE_X_PX + SQUARE_CENTRE_X_PX) / 2.0,
    (SQUARE_CENTRE_X_PX + CROSS_CENTRE_X_PX) / 2.0,
];

/// Whether the square and the X are lit when Xiu starts: no (the user, 2026-12-06: they have "no
/// job yet"). Per window or page, not kept for the next run.
pub const SYMBOL_LIT_AT_START: bool = false;

/// A symbol in the upper-left corner, left to right (the user, 2026-12-06: "circle, triangle,
/// square then X", "RGBY").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Symbol {
    /// Red: shows or hides the shell's text ([`crate::overlay`]).
    Circle,
    /// Green: shows or hides the window's controls (the green dot until 2026-12-06).
    Triangle,
    /// Blue. No job yet (the user, 2026-12-06): a click or a tap lights it or greys it, nothing
    /// else.
    Square,
    /// Yellow. No job yet (the user, 2026-12-06): a click or a tap lights it or greys it, nothing
    /// else.
    Cross,
}

impl Symbol {
    /// The four, left to right.
    pub const ALL: [Symbol; 4] = [
        Symbol::Circle,
        Symbol::Triangle,
        Symbol::Square,
        Symbol::Cross,
    ];

    /// Its place among [`Symbol::ALL`].
    pub fn index(self) -> usize {
        match self {
            Symbol::Circle => 0,
            Symbol::Triangle => 1,
            Symbol::Square => 2,
            Symbol::Cross => 3,
        }
    }

    /// How far its centre is from the surface's left edge at scale 1.
    pub fn centre_x_px(self) -> f64 {
        match self {
            Symbol::Circle => overlay::CENTRE_X_PX,
            Symbol::Triangle => GREEN_CENTRE_X_PX,
            Symbol::Square => SQUARE_CENTRE_X_PX,
            Symbol::Cross => CROSS_CENTRE_X_PX,
        }
    }

    /// What a click or a tap on it lands on.
    pub fn target(self) -> Target {
        match self {
            Symbol::Circle => Target::Red,
            Symbol::Triangle => Target::Green,
            Symbol::Square => Target::Square,
            Symbol::Cross => Target::Cross,
        }
    }

    /// Its name, as the snapshot's flags and the logs say it.
    pub fn name(self) -> &'static str {
        match self {
            Symbol::Circle => "circle",
            Symbol::Triangle => "triangle",
            Symbol::Square => "square",
            Symbol::Cross => "cross",
        }
    }
}

/// `sym`'s box and target on a surface at `scale`: its centre on the row 14 px down, half its
/// 12 px box as the radius (the circle's own), and its 30 px target cut at the splits beside it
/// ([`SPLITS_X_PX`]); the first one's reaches the surface's left edge, the last one's is cut by
/// nothing on its right (its own side: to 89 at scale 1).
pub fn symbol(sym: Symbol, scale: f64) -> Circle {
    let s = scale_of(scale);
    let i = sym.index();
    Circle {
        x: sym.centre_x_px() * s,
        y: overlay::CENTRE_Y_PX * s,
        r: overlay::DIAMETER_PX / 2.0 * s,
        half: overlay::TARGET_PX / 2.0 * s,
        min_x: if i == 0 { 0.0 } else { SPLITS_X_PX[i - 1] * s },
        max_x: if i + 1 < Symbol::ALL.len() {
            SPLITS_X_PX[i] * s
        } else {
            f64::INFINITY
        },
    }
}

/// Where the last symbol's target ends at scale 1 (89): the top strip moves the window right of it.
pub const SYMBOLS_END_X_PX: f64 = CROSS_CENTRE_X_PX + overlay::TARGET_PX / 2.0;

/// A caption button's width at scale 1: Windows 11's.
pub const BUTTON_WIDTH_PX: f64 = 46.0;
/// A caption button's height at scale 1: Windows 11's (the text starts at 35, below it).
pub const BUTTON_HEIGHT_PX: f64 = 32.0;
/// A glyph's side at scale 1: Windows 11's 10 x 10 caption glyphs (Segoe Fluent Icons'; the font
/// is Microsoft's and is not bundled, D21: the glyphs are drawn as shapes).
pub const GLYPH_PX: f64 = 10.0;
/// A glyph's stroke at scale 1.
pub const STROKE_PX: f64 = 1.0;
/// The radius of the maximise and restore squares' corners at scale 1 ("slightly rounded").
pub const CORNER_PX: f64 = 1.0;
/// How far the restore glyph's back square is set up and right of its front one at scale 1.
pub const RESTORE_OFFSET_PX: f64 = 2.0;

/// The width of the border, inside the window's edges, that resizes it at scale 1 (natively,
/// while the window is not maximised). The dots, the glyphs and the text are all further in.
pub const RESIZE_BORDER_PX: f64 = 4.0;
/// How far from a corner, along each edge, the border resizes diagonally at scale 1.
pub const RESIZE_CORNER_PX: f64 = 12.0;
/// The height of the top strip that moves the window at scale 1 (natively): a Windows 11 title
/// bar's, the caption buttons' height. The symbols' and the buttons' targets in it are theirs.
pub const DRAG_STRIP_PX: f64 = 32.0;
/// The window's smallest inner size at scale 1 (natively): the symbols' targets and the three
/// buttons never meet (89 + 3 x 46 = 227 px, with room to spare), and a row of text fits under
/// them. It was 200 while two dots' targets ended at 49.
pub const MIN_SIZE_PX: (f64, f64) = (240.0, 100.0);

/// Two presses on the top strip this close in time make a double click (Windows' default; the OS's
/// own setting is read natively where there is one).
pub const DOUBLE_CLICK_MS: f64 = 500.0;
/// ... and this close in place: the sides of the rectangle, centred on the first press, the second
/// must land in at scale 1 (Windows' SM_CXDOUBLECLK across and SM_CYDOUBLECLK down, both 4 by
/// default).
pub const DOUBLE_CLICK_PX: f64 = 4.0;

/// The triangle (the green dot until 2026-12-06) on a surface at `scale`: the circle's box and
/// row, 20 px to its right, its target from the split (24) to the next (44), 0 to 29 at scale 1.
pub fn green(scale: f64) -> Circle {
    symbol(Symbol::Triangle, scale)
}

/// The square on a surface at `scale`: its target from 44 to 64, 0 to 29 at scale 1.
pub fn square(scale: f64) -> Circle {
    symbol(Symbol::Square, scale)
}

/// The X on a surface at `scale`: its target from 64 to 89, 0 to 29 at scale 1.
pub fn cross(scale: f64) -> Circle {
    symbol(Symbol::Cross, scale)
}

/// A caption button, left to right as Windows has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Minimise,
    Maximise,
    Close,
}

impl Button {
    /// The three, left to right.
    pub const ALL: [Button; 3] = [Button::Minimise, Button::Maximise, Button::Close];

    /// Its place among [`Button::ALL`].
    pub fn index(self) -> usize {
        match self {
            Button::Minimise => 0,
            Button::Maximise => 1,
            Button::Close => 2,
        }
    }

    /// How many buttons are right of it.
    fn places_from_right(self) -> f64 {
        (2 - self.index()) as f64
    }

    /// Its name, as the snapshot's flags take it.
    pub fn name(self) -> &'static str {
        match self {
            Button::Minimise => "minimise",
            Button::Maximise => "maximise",
            Button::Close => "close",
        }
    }

    /// A button by its name (the US spellings too).
    pub fn parse(text: &str) -> Option<Button> {
        match text.trim().to_ascii_lowercase().as_str() {
            "minimise" | "minimize" => Some(Button::Minimise),
            "maximise" | "maximize" => Some(Button::Maximise),
            "close" => Some(Button::Close),
            _ => None,
        }
    }
}

/// Where Xiu runs: its own window, or a browser's page (which cannot be minimised or closed by
/// the page, or moved and resized by it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    Native,
    Browser,
}

impl Host {
    /// Whether a button does something here: all three natively; in a browser maximise only
    /// (full screen), minimise and close are drawn disabled.
    pub fn enabled(self, button: Button) -> bool {
        match self {
            Host::Native => true,
            Host::Browser => button == Button::Maximise,
        }
    }

    /// Whether the window is moved by its top strip and resized from its edges here (natively).
    pub fn moves(self) -> bool {
        self == Host::Native
    }
}

/// A rectangle in physical pixels: its left and top edges are in it, its right and bottom ones are
/// not (as a pixel's), so rectangles side by side share no point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Bounds {
    pub fn width(&self) -> f64 {
        self.right - self.left
    }

    pub fn height(&self) -> f64 {
        self.bottom - self.top
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        self.left <= x && x < self.right && self.top <= y && y < self.bottom
    }

    /// Whether the two share any point.
    pub fn overlaps(&self, other: &Bounds) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }
}

/// A button's size at `scale`, in whole physical pixels (58 x 40 at 1.25, 92 x 64 at 2), so its
/// edges and its background fall on pixel edges.
pub fn button_size(scale: f64) -> (f64, f64) {
    let s = scale_of(scale);
    (
        (BUTTON_WIDTH_PX * s).round(),
        (BUTTON_HEIGHT_PX * s).round(),
    )
}

/// Where `button` is on a surface `width` physical pixels wide at `scale`: flush with the top and
/// the right edge, close rightmost, maximise left of it, minimise left of that, side by side.
pub fn button(button: Button, width: u32, scale: f64) -> Bounds {
    let (w, h) = button_size(scale);
    let right = f64::from(width) - button.places_from_right() * w;
    Bounds {
        left: right - w,
        top: 0.0,
        right,
        bottom: h,
    }
}

/// What a button's glyph is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A horizontal line across the glyph's middle.
    Minimise,
    /// A square outline with slightly rounded corners.
    Maximise,
    /// A smaller square in front, low and left, and the top and right of a second one behind it,
    /// set up and right: "restore down", while maximised or full screen.
    Restore,
    /// An X from corner to corner.
    Close,
}

/// The glyph `button` shows: maximise's is restore's while the window is maximised (natively) or
/// full screen (in a browser).
pub fn shape(button: Button, restore: bool) -> Shape {
    match button {
        Button::Minimise => Shape::Minimise,
        Button::Maximise if restore => Shape::Restore,
        Button::Maximise => Shape::Maximise,
        Button::Close => Shape::Close,
    }
}

/// A glyph's box and strokes, in physical pixels: its square's left and top edge and side (whole
/// pixels, centred in the button to the pixel below and left), the stroke's width (whole pixels,
/// at least one), its corners' radius, and the restore glyph's offset (whole pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub shape: Shape,
    pub left: f64,
    pub top: f64,
    pub side: f64,
    pub stroke: f64,
    pub radius: f64,
    pub offset: f64,
}

impl Glyph {
    /// The glyph's square.
    pub fn bounds(&self) -> Bounds {
        Bounds {
            left: self.left,
            top: self.top,
            right: self.left + self.side,
            bottom: self.top + self.side,
        }
    }
}

/// The glyph of `button` (in `bounds`, its place) at `scale`: 10 x 10 px of 1 px strokes at 1,
/// 13 x 13 of 1 at 1.25, 20 x 20 of 2 at 2.
pub fn glyph(button: Button, restore: bool, bounds: Bounds, scale: f64) -> Glyph {
    let s = scale_of(scale);
    let side = (GLYPH_PX * s).round();
    Glyph {
        shape: shape(button, restore),
        left: bounds.left + ((bounds.width() - side) / 2.0).floor(),
        top: bounds.top + ((bounds.height() - side) / 2.0).floor(),
        side,
        stroke: (STROKE_PX * s).round().max(1.0),
        radius: CORNER_PX * s,
        offset: (RESTORE_OFFSET_PX * s).round().max(1.0),
    }
}

/// An edge or a corner the window is resized from (winit's `ResizeDirection`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    North,
    South,
    East,
    West,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
}

/// What a click or a tap can land on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The red circle: the shell's text.
    Red,
    /// The green triangle: the controls.
    Green,
    /// The blue square: no job yet (the user, 2026-12-06), it only lights or greys.
    Square,
    /// The yellow X: no job yet (the user, 2026-12-06), it only lights or greys.
    Cross,
    Button(Button),
}

impl Target {
    /// The symbol it is, if it is one.
    pub fn symbol(self) -> Option<Symbol> {
        match self {
            Target::Red => Some(Symbol::Circle),
            Target::Green => Some(Symbol::Triangle),
            Target::Square => Some(Symbol::Square),
            Target::Cross => Some(Symbol::Cross),
            Target::Button(_) => None,
        }
    }
}

/// The part of the surface a point is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// The shell's own: a press there is not the controls'.
    Content,
    Target(Target),
    /// The top strip, outside the symbols and the buttons: it moves the window (natively).
    Drag,
    /// The border along the edges: it resizes the window (natively, while not maximised).
    Resize(Edge),
}

/// Where everything is now: the surface's size and scale, where Xiu runs, whether the controls are
/// shown, whether the window is maximised or full screen (`restore`), whether maximise can act at
/// all (`maximise`), and whether the square and the X are lit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub size: (u32, u32),
    pub scale: f64,
    pub host: Host,
    pub controls: bool,
    pub restore: bool,
    /// Whether maximise can act here: always natively; in a browser only where the page may go
    /// full screen (`document.fullscreenEnabled`: not in an iframe without `allow="fullscreen"`,
    /// not in a browser that has no full screen for a page). Where it cannot, maximise is drawn
    /// disabled and does nothing, as minimise and close are.
    pub maximise: bool,
    /// Whether the square is lit (blue) or grey; no job yet (the user, 2026-12-06).
    pub square: bool,
    /// Whether the X is lit (yellow) or grey; no job yet (the user, 2026-12-06).
    pub cross: bool,
}

impl Layout {
    /// As Xiu starts on `host`: the controls hidden, not maximised; its size and scale given when
    /// the window has them.
    pub fn new(host: Host) -> Self {
        Layout {
            size: (0, 0),
            scale: 1.0,
            host,
            controls: SHOWN_AT_START,
            restore: false,
            maximise: true,
            square: SYMBOL_LIT_AT_START,
            cross: SYMBOL_LIT_AT_START,
        }
    }

    pub fn red(&self) -> Circle {
        overlay::circle(self.scale)
    }

    pub fn green(&self) -> Circle {
        green(self.scale)
    }

    /// A symbol's box and target.
    pub fn symbol(&self, sym: Symbol) -> Circle {
        symbol(sym, self.scale)
    }

    pub fn button(&self, b: Button) -> Bounds {
        button(b, self.size.0, self.scale)
    }

    pub fn glyph(&self, b: Button) -> Glyph {
        glyph(b, self.restore, self.button(b), self.scale)
    }

    /// Whether `button` can act here (it is drawn disabled where it cannot): enabled where Xiu runs
    /// ([`Host::enabled`]), and maximise only where it can act at all (`maximise`).
    pub fn usable(&self, button: Button) -> bool {
        self.host.enabled(button) && (button != Button::Maximise || self.maximise)
    }

    /// Whether a click or a tap on `target` does something now: the symbols always; a button
    /// while the controls are shown, if it can act here ([`Layout::usable`]).
    pub fn enabled(&self, target: Target) -> bool {
        match target {
            Target::Red | Target::Green | Target::Square | Target::Cross => true,
            Target::Button(b) => self.controls && self.usable(b),
        }
    }

    /// The edge or corner the point (`x`, `y`) resizes the window from, if any: natively, while
    /// not maximised, within [`RESIZE_BORDER_PX`] of an edge (diagonally within
    /// [`RESIZE_CORNER_PX`] of a corner).
    pub fn edge(&self, x: f64, y: f64) -> Option<Edge> {
        if !self.host.moves() || self.restore {
            return None;
        }
        let s = scale_of(self.scale);
        let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
        let (b, c) = (RESIZE_BORDER_PX * s, RESIZE_CORNER_PX * s);
        let (left, right, top, bottom) = (x < b, x >= w - b, y < b, y >= h - b);
        if !(left || right || top || bottom) {
            return None;
        }
        let north = top || ((left || right) && y < c);
        let south = bottom || ((left || right) && y >= h - c);
        let west = left || ((top || bottom) && x < c);
        let east = right || ((top || bottom) && x >= w - c);
        Some(match (north, south, west, east) {
            (true, _, true, _) => Edge::NorthWest,
            (true, _, _, true) => Edge::NorthEast,
            (_, true, true, _) => Edge::SouthWest,
            (_, true, _, true) => Edge::SouthEast,
            (true, ..) => Edge::North,
            (_, true, ..) => Edge::South,
            (_, _, true, _) => Edge::West,
            _ => Edge::East,
        })
    }

    /// The part the point (`x`, `y`), in physical pixels, is on: the resizing border first, then
    /// the buttons (while shown), the symbols, the top strip, and else the shell's. A point off the
    /// surface is the shell's (nothing).
    pub fn zone(&self, x: f64, y: f64) -> Zone {
        let (w, h) = (f64::from(self.size.0), f64::from(self.size.1));
        if !(0.0..w).contains(&x) || !(0.0..h).contains(&y) {
            return Zone::Content;
        }
        if let Some(edge) = self.edge(x, y) {
            return Zone::Resize(edge);
        }
        if self.controls
            && let Some(b) = Button::ALL
                .into_iter()
                .find(|b| self.button(*b).contains(x, y))
        {
            return Zone::Target(Target::Button(b));
        }
        if let Some(sym) = Symbol::ALL
            .into_iter()
            .find(|sym| self.symbol(*sym).hit(x, y))
        {
            return Zone::Target(sym.target());
        }
        if self.host.moves() && y < DRAG_STRIP_PX * scale_of(self.scale) {
            return Zone::Drag;
        }
        Zone::Content
    }
}

/// How a button looks now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// No background, the glyph white.
    Rest,
    /// The pointer is over it: white at 6% behind the glyph (close: #C42B1C).
    Hover,
    /// A press that began on it is held, over it: white at 4% (close: #C42B1C at 90%).
    Pressed,
    /// It does nothing here (minimise and close in a browser): the glyph at 36%, never a hover.
    Disabled,
}

/// What xiu-render draws over the scheme: the red circle (the shell's text shown or not), the
/// green triangle and the controls (shown or not), the square and the X (lit or not), the maximise
/// or restore glyph, and each button's look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chrome {
    pub overlay: bool,
    pub controls: bool,
    pub restore: bool,
    pub looks: [Look; 3],
    /// The square lit (blue) or grey.
    pub square: bool,
    /// The X lit (yellow) or grey.
    pub cross: bool,
}

impl Chrome {
    /// The chrome with `hover` the button the pointer is over and `pressed` the one a held press
    /// began on (and is over): a disabled button is drawn disabled whatever the pointer does, and
    /// a hover is shown only while nothing is pressed. The square and the X grey, as Xiu starts.
    pub fn new(
        overlay: bool,
        controls: bool,
        restore: bool,
        host: Host,
        hover: Option<Button>,
        pressed: Option<Button>,
    ) -> Self {
        let look = |b: Button| {
            if !host.enabled(b) {
                Look::Disabled
            } else if pressed == Some(b) {
                Look::Pressed
            } else if hover == Some(b) && pressed.is_none() {
                Look::Hover
            } else {
                Look::Rest
            }
        };
        Chrome {
            overlay,
            controls,
            restore,
            looks: Button::ALL.map(look),
            square: SYMBOL_LIT_AT_START,
            cross: SYMBOL_LIT_AT_START,
        }
    }

    /// Whether `sym` is drawn coloured (on) or grey (off).
    pub fn lit(&self, sym: Symbol) -> bool {
        match sym {
            Symbol::Circle => self.overlay,
            Symbol::Triangle => self.controls,
            Symbol::Square => self.square,
            Symbol::Cross => self.cross,
        }
    }

    /// As Xiu starts: the controls hidden, the square and the X grey, nothing under the pointer.
    pub fn at_start(overlay: bool, host: Host) -> Self {
        Chrome::new(overlay, SHOWN_AT_START, false, host, None, None)
    }

    pub fn look(&self, button: Button) -> Look {
        self.looks[button.index()]
    }
}

/// What the window is to do after a pointer event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Show or hide the shell's text (the red circle).
    ToggleOverlay,
    /// The controls were shown or hidden (the green triangle): draw again.
    ToggleControls,
    /// The square was lit or greyed: draw again, nothing else (no job yet, the user, 2026-12-06).
    ToggleSquare,
    /// The X was lit or greyed: draw again, nothing else (no job yet, the user, 2026-12-06).
    ToggleCross,
    Minimise,
    /// Maximise, or restore when maximised (natively); full screen on or off (in a browser).
    MaximiseRestore,
    /// Close the window, as its OS close request does (Xiu's own clean exit).
    Close,
    /// Let the OS move the window with the pointer (winit's drag_window).
    Drag,
    /// Let the OS resize the window from this edge (winit's drag_resize_window).
    Resize(Edge),
}

/// The pointer's look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    /// The arrow: on the shell's text, the top strip and the buttons (as Windows' caption buttons).
    Default,
    /// The hand: on the symbols.
    Hand,
    /// The OS's sizing arrows for an edge.
    Resize(Edge),
}

/// What a pointer event did: an action to take, the cursor to show when it changed, and whether
/// the chrome looks different (a frame to draw).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub action: Option<Action>,
    pub cursor: Option<Cursor>,
    pub redraw: bool,
}

/// What a double click is: how close in time (milliseconds) and in place (the width `px` and the
/// height `py` of a rectangle, logical pixels) the second press must be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoubleClick {
    pub ms: f64,
    pub px: f64,
    pub py: f64,
}

impl Default for DoubleClick {
    fn default() -> Self {
        DoubleClick {
            ms: DOUBLE_CLICK_MS,
            px: DOUBLE_CLICK_PX,
            py: DOUBLE_CLICK_PX,
        }
    }
}

impl DoubleClick {
    /// The OS's own setting as it reads it (Windows: GetDoubleClickTime, and SM_CXDOUBLECLK and
    /// SM_CYDOUBLECLK at 96 DPI); a value that is not there (0, or below) keeps Xiu's default.
    pub fn from_os(ms: u32, width: i32, height: i32) -> Self {
        let d = DoubleClick::default();
        let or = |v: i32, default: f64| if v > 0 { f64::from(v) } else { default };
        DoubleClick {
            ms: if ms > 0 { f64::from(ms) } else { d.ms },
            px: or(width, d.px),
            py: or(height, d.py),
        }
    }
}

/// The pointer over the symbols, the controls, the top strip and the border: where the mouse is, the
/// target a held press began on, the finger that touched one, and the last press on the top strip
/// (for a double click). A click acts when the button is pressed and released on the same target (a
/// press that slides off and is released elsewhere does nothing, as with any button, and shows the
/// button at rest while it is off it); a tap likewise, one finger at a time. A press on the top
/// strip moves the window and one on the border resizes it, at once (the OS takes the pointer).
/// A press elsewhere is not the controls': the window gives the shell its focus as before.
#[derive(Clone, Debug)]
pub struct Pointer {
    layout: Layout,
    double: DoubleClick,
    /// The mouse's last place, in physical pixels; none until it moved over the surface, or after
    /// it left.
    at: Option<(f64, f64)>,
    /// A press of the main button began on this target.
    armed: Option<Target>,
    /// The finger whose touch began on a target, and that target.
    finger: Option<(u64, Target)>,
    /// The last press on the top strip: when (milliseconds) and where on the screen (the press
    /// plus [`Pointer::origin`] then).
    last_drag: Option<(f64, f64, f64)>,
    /// Where the window is on the screen, in physical pixels (natively winit's outer position, at
    /// open and at each `Moved`; 0,0 where it is never told, as in a browser).
    origin: (f64, f64),
}

impl Pointer {
    pub fn new(layout: Layout, double: DoubleClick) -> Self {
        Pointer {
            layout,
            double,
            at: None,
            armed: None,
            finger: None,
            last_drag: None,
            origin: (0.0, 0.0),
        }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Whether the controls are shown now.
    pub fn controls(&self) -> bool {
        self.layout.controls
    }

    /// Whether a press or a finger that began on a target is held now (its release decides).
    pub fn held(&self) -> bool {
        self.armed.is_some() || self.finger.is_some()
    }

    /// The part the mouse is over now.
    pub fn zone(&self) -> Zone {
        self.at
            .map_or(Zone::Content, |(x, y)| self.layout.zone(x, y))
    }

    /// The cursor the pointer has now.
    pub fn cursor(&self) -> Cursor {
        match self.zone() {
            Zone::Target(t) if t.symbol().is_some() => Cursor::Hand,
            Zone::Resize(edge) => Cursor::Resize(edge),
            _ => Cursor::Default,
        }
    }

    /// How `button` looks now.
    pub fn look(&self, button: Button) -> Look {
        let target = Target::Button(button);
        if !self.layout.usable(button) {
            Look::Disabled
        } else if (self.armed == Some(target) && self.zone() == Zone::Target(target))
            || self.finger.is_some_and(|(_, t)| t == target)
        {
            Look::Pressed
        } else if self.zone() == Zone::Target(target) && !self.held() {
            Look::Hover
        } else {
            Look::Rest
        }
    }

    /// Whether the square is lit now.
    pub fn square(&self) -> bool {
        self.layout.square
    }

    /// Whether the X is lit now.
    pub fn cross(&self) -> bool {
        self.layout.cross
    }

    /// What to draw now, the shell's text `overlay` shown or not.
    pub fn chrome(&self, overlay: bool) -> Chrome {
        Chrome {
            overlay,
            controls: self.layout.controls,
            restore: self.layout.restore,
            looks: Button::ALL.map(|b| self.look(b)),
            square: self.layout.square,
            cross: self.layout.cross,
        }
    }

    fn state(&self) -> (Cursor, Chrome) {
        (self.cursor(), self.chrome(false))
    }

    fn outcome(&self, before: (Cursor, Chrome), action: Option<Action>) -> Outcome {
        let (cursor, chrome) = self.state();
        Outcome {
            action,
            cursor: (cursor != before.0).then_some(cursor),
            redraw: chrome != before.1,
        }
    }

    fn relayout(&mut self, change: impl FnOnce(&mut Layout)) -> Outcome {
        let before = self.state();
        change(&mut self.layout);
        self.outcome(before, None)
    }

    /// The surface's size changed.
    pub fn set_size(&mut self, size: (u32, u32)) -> Outcome {
        self.relayout(|l| l.size = size)
    }

    /// The surface's scale changed (another monitor, a browser's zoom).
    pub fn set_scale(&mut self, scale: f64) -> Outcome {
        self.relayout(|l| l.scale = scale_of(scale))
    }

    /// The window was maximised or restored (natively), or went full screen or back (in a
    /// browser): the restore glyph, and no resizing border while maximised.
    pub fn set_restore(&mut self, restore: bool) -> Outcome {
        self.relayout(|l| l.restore = restore)
    }

    /// Whether maximise can act at all (in a browser, whether the page may go full screen).
    pub fn set_maximise(&mut self, allowed: bool) -> Outcome {
        self.relayout(|l| l.maximise = allowed)
    }

    /// The window is at (`x`, `y`) on the screen, in physical pixels (natively; at open, and each
    /// time it moved: dragged by its strip, snapped, moved by the OS). Two presses on the strip
    /// are compared where they are on the screen, as Windows compares them: the window's own
    /// pixels stay the same under a pointer that drags the window along, so a press, a drag and a
    /// press again where the pointer let go are as far apart as the window moved (another drag),
    /// while a first click that wobbled a pixel, and moved the window that pixel, is still the
    /// first of a double click.
    pub fn window_at(&mut self, x: f64, y: f64) -> Outcome {
        self.origin = (x, y);
        Outcome::default()
    }

    /// What a click or a tap on `target` does.
    fn activate(&mut self, target: Target) -> Action {
        match target {
            Target::Red => Action::ToggleOverlay,
            Target::Green => {
                self.layout.controls = !self.layout.controls;
                Action::ToggleControls
            }
            Target::Square => {
                self.layout.square = !self.layout.square;
                Action::ToggleSquare
            }
            Target::Cross => {
                self.layout.cross = !self.layout.cross;
                Action::ToggleCross
            }
            Target::Button(Button::Minimise) => Action::Minimise,
            Target::Button(Button::Maximise) => Action::MaximiseRestore,
            Target::Button(Button::Close) => Action::Close,
        }
    }

    /// The mouse moved to (`x`, `y`), in physical pixels.
    pub fn moved(&mut self, x: f64, y: f64) -> Outcome {
        let before = self.state();
        self.at = Some((x, y));
        self.outcome(before, None)
    }

    /// The mouse left the surface: a press that began on a target is given up.
    pub fn left(&mut self) -> Outcome {
        let before = self.state();
        self.at = None;
        self.armed = None;
        self.outcome(before, None)
    }

    /// The main button was pressed where the mouse is, `now` milliseconds into the window's
    /// clock: on a target that does something it is armed; on the top strip the window is moved,
    /// or maximised or restored when it is the second press of a double click there; on the border
    /// it is resized.
    pub fn pressed(&mut self, now: f64) -> Outcome {
        let before = self.state();
        self.armed = None;
        let Some((x, y)) = self.at else {
            return self.outcome(before, None);
        };
        let mut action = None;
        let mut strip_press = None;
        match self.layout.zone(x, y) {
            Zone::Target(t) if self.layout.enabled(t) => self.armed = Some(t),
            Zone::Drag => {
                let s = scale_of(self.layout.scale);
                let (half_x, half_y) = (self.double.px * s / 2.0, self.double.py * s / 2.0);
                let (sx, sy) = (x + self.origin.0, y + self.origin.1);
                let double = self.last_drag.is_some_and(|(t0, x0, y0)| {
                    (0.0..=self.double.ms).contains(&(now - t0))
                        && (sx - x0).abs() <= half_x
                        && (sy - y0).abs() <= half_y
                });
                if double {
                    action = Some(Action::MaximiseRestore);
                } else {
                    action = Some(Action::Drag);
                    strip_press = Some((now, sx, sy));
                }
            }
            Zone::Resize(edge) => action = Some(Action::Resize(edge)),
            Zone::Target(_) | Zone::Content => {}
        }
        // a double click is two presses on the strip in a row: any other press starts again
        self.last_drag = strip_press;
        self.outcome(before, action)
    }

    /// The main button was released where the mouse is: a press that began on a target and ends
    /// on it acts.
    pub fn released(&mut self) -> Outcome {
        let before = self.state();
        let began = self.armed.take();
        let ends = self.zone();
        let action = began
            .filter(|t| ends == Zone::Target(*t))
            .map(|t| self.activate(t));
        self.outcome(before, action)
    }

    /// A finger touched the surface at (`x`, `y`): one that lands on a target that does something
    /// is followed, unless another finger is followed already. A finger does not move or resize the
    /// window.
    pub fn touch_started(&mut self, finger: u64, x: f64, y: f64) -> Outcome {
        let before = self.state();
        if self.finger.is_none()
            && let Zone::Target(t) = self.layout.zone(x, y)
            && self.layout.enabled(t)
        {
            self.finger = Some((finger, t));
        }
        self.outcome(before, None)
    }

    /// A finger was lifted at (`x`, `y`): the followed one lifted on its target acts.
    pub fn touch_ended(&mut self, finger: u64, x: f64, y: f64) -> Outcome {
        let before = self.state();
        let Some((id, target)) = self.finger else {
            return self.outcome(before, None);
        };
        if id != finger {
            return self.outcome(before, None);
        }
        self.finger = None;
        let action =
            (self.layout.zone(x, y) == Zone::Target(target)).then(|| self.activate(target));
        self.outcome(before, action)
    }

    /// A touch was cancelled (the system took it: a gesture, a palm): the followed finger is no
    /// longer followed, and nothing acts.
    pub fn touch_cancelled(&mut self, finger: u64) -> Outcome {
        let before = self.state();
        if self.finger.is_some_and(|(id, _)| id == finger) {
            self.finger = None;
        }
        self.outcome(before, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::{circle, text_top_px};

    const SCALES: [f64; 3] = [1.0, 1.25, 2.0];
    const SIZE: (u32, u32) = (1280, 720);

    fn layout(host: Host, scale: f64, controls: bool, restore: bool) -> Layout {
        let s = scale_of(scale);
        Layout {
            size: (
                (f64::from(SIZE.0) * s).round() as u32,
                (f64::from(SIZE.1) * s).round() as u32,
            ),
            scale,
            host,
            controls,
            restore,
            maximise: true,
            square: false,
            cross: false,
        }
    }

    fn pointer(host: Host, scale: f64, controls: bool) -> Pointer {
        Pointer::new(layout(host, scale, controls, false), DoubleClick::default())
    }

    /// The centre of a rectangle.
    fn mid(b: Bounds) -> (f64, f64) {
        ((b.left + b.right) / 2.0, (b.top + b.bottom) / 2.0)
    }

    fn click(p: &mut Pointer, (x, y): (f64, f64), now: f64) -> Option<Action> {
        p.moved(x, y);
        let down = p.pressed(now);
        if down.action.is_some() {
            return down.action;
        }
        p.released().action
    }

    #[test]
    fn the_green_dot_is_the_red_one_s_size_on_its_row_20_px_to_its_right() {
        for s in SCALES {
            let (red, green) = (circle(s), green(s));
            assert!((green.r * 2.0 - 12.0 * s).abs() < 1e-9, "{s}");
            assert!((green.x - 34.0 * s).abs() < 1e-9, "{s}");
            assert!((green.y - 14.0 * s).abs() < 1e-9 && green.y == red.y, "{s}");
            assert!((green.x - red.x - 20.0 * s).abs() < 1e-9, "{s}");
            // an 8 px gap between the two circles' edges, as macOS's buttons
            assert!(((green.x - green.r) - (red.x + red.r) - 8.0 * s).abs() < 1e-9);
            // its target: from the midpoint to the circle (24) to the one to the square (44; 49
            // until the square came, 2026-12-06), 0 to 29
            let (l, t, r, b) = green.target();
            assert!((l - 24.0 * s).abs() < 1e-9 && t == 0.0, "{s}: {l},{t}");
            assert!(
                (r - 44.0 * s).abs() < 1e-9 && (b - 29.0 * s).abs() < 1e-9,
                "{s}"
            );
            assert!(f64::from(text_top_px(s)) >= b, "{s}: the text below it");
        }
    }

    #[test]
    fn the_two_dots_targets_meet_at_the_midpoint_and_never_overlap() {
        for s in SCALES {
            let (red, green) = (circle(s), green(s));
            assert_eq!(red.target().2, green.target().0, "{s}: they meet");
            assert!(
                (red.target().2 - (red.x + green.x) / 2.0).abs() < 1e-9,
                "{s}"
            );
            // every point of the band: on one of them or neither, never both; each circle's own
            // pixels are its own
            let step = 0.25;
            let mut y = 0.0;
            while y < 30.0 * s {
                let mut x = 0.0;
                while x < 54.0 * s {
                    assert!(
                        !(red.hit(x, y) && green.hit(x, y)),
                        "{s}: {x},{y} hits both"
                    );
                    let (dr, dg) = (
                        ((x - red.x).powi(2) + (y - red.y).powi(2)).sqrt(),
                        ((x - green.x).powi(2) + (y - green.y).powi(2)).sqrt(),
                    );
                    if dr <= red.r {
                        assert!(red.hit(x, y), "{s}: {x},{y} on the red circle");
                    }
                    if dg <= green.r {
                        assert!(green.hit(x, y), "{s}: {x},{y} on the green dot");
                    }
                    x += step;
                }
                y += step;
            }
            // just left of the split is the red one's, the split itself the green one's
            let split = 24.0 * s;
            assert!(red.hit(split - 0.01, 14.0 * s) && !green.hit(split - 0.01, 14.0 * s));
            assert!(green.hit(split, 14.0 * s) && !red.hit(split, 14.0 * s));
        }
    }

    /// The user, 2026-12-06: "change the dots on the corner of the terminal to symbols about the
    /// same size, same effect, same deal, first one (left to right) is circle, triangle, square
    /// then X".
    #[test]
    fn the_four_symbols_sit_in_12_px_boxes_20_px_apart_on_the_dots_row() {
        assert_eq!(
            Symbol::ALL.map(Symbol::centre_x_px),
            [14.0, 34.0, 54.0, 74.0]
        );
        assert_eq!(SPLITS_X_PX, [24.0, 44.0, 64.0]);
        assert_eq!(SYMBOLS_END_X_PX, 89.0);
        assert_eq!(
            Symbol::ALL.map(Symbol::name),
            ["circle", "triangle", "square", "cross"]
        );
        // left to right, each target its own: (left, right) at scale 1
        let spans = [(0.0, 24.0), (24.0, 44.0), (44.0, 64.0), (64.0, 89.0)];
        for s in [1.0, 1.25, 1.5, 2.0] {
            for (sym, (left, right)) in Symbol::ALL.into_iter().zip(spans) {
                let c = symbol(sym, s);
                assert_eq!(
                    sym.index(),
                    Symbol::ALL.iter().position(|o| *o == sym).unwrap()
                );
                // the dot's box: 12 px across, its centre on the row 14 down
                assert!((c.r * 2.0 - 12.0 * s).abs() < 1e-9, "{s} {sym:?}");
                assert!((c.y - 14.0 * s).abs() < 1e-9, "{s} {sym:?}");
                let want_x = 14.0 + 20.0 * sym.index() as f64;
                assert!((c.x - want_x * s).abs() < 1e-9, "{s} {sym:?}: {}", c.x);
                // 20 px apart: an 8 px gap between neighbouring boxes
                if sym.index() > 0 {
                    let before = symbol(Symbol::ALL[sym.index() - 1], s);
                    assert!((c.x - before.x - 20.0 * s).abs() < 1e-9, "{s} {sym:?}");
                    assert!(((c.x - c.r) - (before.x + before.r) - 8.0 * s).abs() < 1e-9);
                }
                // the target: a 30 px finger's square, cut at the splits beside it
                assert!((c.half * 2.0 - 30.0 * s).abs() < 1e-9, "{s} {sym:?}");
                let (l, t, r, b) = c.target();
                assert!((l - left * s).abs() < 1e-9, "{s} {sym:?}: left {l}");
                assert!((r - right * s).abs() < 1e-9, "{s} {sym:?}: right {r}");
                assert!(t == 0.0 && (b - 29.0 * s).abs() < 1e-9, "{s} {sym:?}");
                // the box whole inside its target, and the text below it
                assert!(
                    l <= c.x - c.r && c.x + c.r < r && c.y + c.r < b,
                    "{s} {sym:?}"
                );
                assert!(f64::from(text_top_px(s)) >= b, "{s} {sym:?}");
                assert_eq!(
                    Layout {
                        scale: s,
                        ..Layout::new(Host::Native)
                    }
                    .symbol(sym),
                    c
                );
            }
            // the circle and the triangle are where the red circle and the green dot were
            assert_eq!(symbol(Symbol::Circle, s), circle(s), "{s}");
            assert_eq!(symbol(Symbol::Triangle, s), green(s), "{s}");
            assert_eq!(symbol(Symbol::Square, s), square(s), "{s}");
            assert_eq!(symbol(Symbol::Cross, s), cross(s), "{s}");
        }
        // a scale that is not a number is taken as 1
        assert_eq!(symbol(Symbol::Cross, f64::NAN), symbol(Symbol::Cross, 1.0));
    }

    #[test]
    fn the_four_targets_meet_at_the_midpoints_and_never_overlap() {
        for s in [1.0, 1.25, 1.5, 2.0] {
            let all = Symbol::ALL.map(|sym| symbol(sym, s));
            for pair in all.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                assert_eq!(a.target().2, b.target().0, "{s}: they meet");
                assert!(
                    (a.target().2 - (a.x + b.x) / 2.0).abs() < 1e-9,
                    "{s}: the midpoint"
                );
                // just left of the split is the left one's, the split itself the right one's
                let split = a.target().2;
                assert!(a.hit(split - 0.01, a.y) && !b.hit(split - 0.01, a.y), "{s}");
                assert!(b.hit(split, a.y) && !a.hit(split, a.y), "{s}");
            }
            // every point of the row's band: on one target or none, never two; each symbol's own
            // box is its own
            let step = 0.25;
            let mut y = 0.0;
            while y < 32.0 * s {
                let mut x = 0.0;
                while x < 100.0 * s {
                    let hits: Vec<usize> = (0..4).filter(|i| all[*i].hit(x, y)).collect();
                    assert!(hits.len() <= 1, "{s}: {x},{y} hits {hits:?}");
                    for (i, c) in all.iter().enumerate() {
                        if (x - c.x).abs() <= c.r && (y - c.y).abs() <= c.r {
                            assert_eq!(hits, vec![i], "{s}: {x},{y} in box {i}");
                        }
                    }
                    x += step;
                }
                y += step;
            }
        }
    }

    #[test]
    fn a_click_or_a_tap_on_each_symbol_toggles_its_own_state_and_nothing_else() {
        for s in [1.0, 1.5, 2.0] {
            for host in [Host::Native, Host::Browser] {
                let mut p = pointer(host, s, false);
                // at start: the controls hidden, the square and the X grey
                assert!(!p.square() && !p.cross() && !p.controls());
                assert_eq!(p.chrome(false), Chrome::at_start(false, host));
                let want = [
                    Action::ToggleOverlay,
                    Action::ToggleControls,
                    Action::ToggleSquare,
                    Action::ToggleCross,
                ];
                for (sym, action) in Symbol::ALL.into_iter().zip(want) {
                    let c = symbol(sym, s);
                    let before = (p.controls(), p.square(), p.cross(), *p.layout());
                    // the hand over each, as over the dots
                    p.moved(c.x, c.y);
                    assert_eq!(p.cursor(), Cursor::Hand, "{s} {sym:?}");
                    p.pressed(0.0);
                    assert!(p.held(), "{s} {sym:?}");
                    let up = p.released();
                    assert_eq!(up.action, Some(action), "{s} {host:?} {sym:?}");
                    let after = (p.controls(), p.square(), p.cross());
                    // only its own state moved (the circle's is the shell's: none here)
                    let flipped = [
                        before.0 != after.0,
                        before.1 != after.1,
                        before.2 != after.2,
                    ];
                    let own = match sym {
                        Symbol::Circle => [false, false, false],
                        Symbol::Triangle => [true, false, false],
                        Symbol::Square => [false, true, false],
                        Symbol::Cross => [false, false, true],
                    };
                    assert_eq!(flipped, own, "{s} {host:?} {sym:?}");
                    assert_eq!(up.redraw, sym != Symbol::Circle, "{s} {sym:?}: drawn again");
                    // the chrome: lit as the state says
                    let chrome = p.chrome(false);
                    assert_eq!(chrome.lit(Symbol::Square), p.square());
                    assert_eq!(chrome.lit(Symbol::Cross), p.cross());
                    assert_eq!(chrome.lit(Symbol::Triangle), p.controls());
                    // nothing else in the layout moved
                    let mut l = *p.layout();
                    l.controls = before.3.controls;
                    l.square = before.3.square;
                    l.cross = before.3.cross;
                    assert_eq!(l, before.3, "{s} {sym:?}");
                }
                assert!(p.controls() && p.square() && p.cross());
                // a tap on each: back off
                for sym in [Symbol::Square, Symbol::Cross] {
                    let c = symbol(sym, s);
                    p.touch_started(9, c.x, c.y);
                    let want = if sym == Symbol::Square {
                        Action::ToggleSquare
                    } else {
                        Action::ToggleCross
                    };
                    assert_eq!(p.touch_ended(9, c.x, c.y).action, Some(want), "{s} {sym:?}");
                }
                assert!(!p.square() && !p.cross() && p.controls());
                // pressed on the square, released on the X: nothing
                let (sq, x) = (square(s), cross(s));
                p.moved(sq.x, sq.y);
                p.pressed(0.0);
                p.moved(x.x, x.y);
                assert_eq!(p.released().action, None, "{s}");
                assert!(!p.square() && !p.cross());
            }
        }
    }

    #[test]
    fn the_square_and_the_x_change_nothing_but_their_own_colour() {
        for s in [1.0, 1.5, 2.0] {
            for host in [Host::Native, Host::Browser] {
                for controls in [false, true] {
                    let mut p = pointer(host, s, controls);
                    let start = p.chrome(true);
                    let zones = |p: &Pointer| {
                        let l = *p.layout();
                        let (w, h) = (f64::from(l.size.0), f64::from(l.size.1));
                        let mut out = Vec::new();
                        let mut y = 0.0;
                        while y < h {
                            let mut x = 0.0;
                            while x < w {
                                out.push(l.zone(x, y));
                                x += 7.0 * s;
                            }
                            y += 11.0 * s;
                        }
                        out
                    };
                    let map = zones(&p);
                    for (i, sym) in [Symbol::Square, Symbol::Cross, Symbol::Square, Symbol::Cross]
                        .into_iter()
                        .enumerate()
                    {
                        let c = symbol(sym, s);
                        let out = {
                            p.moved(c.x, c.y);
                            p.pressed(1000.0 * i as f64);
                            p.released()
                        };
                        // an action that only says it toggled; no window action, no new cursor
                        assert!(
                            matches!(out.action, Some(Action::ToggleSquare | Action::ToggleCross)),
                            "{s} {sym:?}"
                        );
                        assert!(out.redraw && out.cursor.is_none(), "{s} {sym:?}");
                        let now = p.chrome(true);
                        // the overlay, the controls, the glyph and every button's look as before
                        assert_eq!(
                            (now.overlay, now.controls, now.restore),
                            (start.overlay, start.controls, start.restore),
                            "{s} {sym:?}"
                        );
                        assert_eq!(now.looks, start.looks, "{s} {sym:?}");
                        // every part where it was
                        assert_eq!(zones(&p), map, "{s} {host:?} {sym:?}");
                    }
                    // two clicks each: grey again, the chrome as it started
                    assert_eq!(p.chrome(true), start, "{s} {host:?}");
                }
            }
        }
    }

    #[test]
    fn the_top_strip_starts_right_of_the_last_target() {
        for s in [1.0, 1.25, 1.5, 2.0] {
            let l = layout(Host::Native, s, false, false);
            let end = SYMBOLS_END_X_PX * s;
            assert_eq!(cross(s).target().2, end, "{s}");
            for y in [0.5 * s, 14.0 * s, 28.5 * s] {
                // the resizing border at the very top aside
                if l.edge(end - 0.01, y).is_some() {
                    continue;
                }
                assert_eq!(
                    l.zone(end - 0.01, y),
                    Zone::Target(Target::Cross),
                    "{s} {y}"
                );
                assert_eq!(l.zone(end, y), Zone::Drag, "{s} {y}");
                assert_eq!(l.zone(end + 20.0 * s, y), Zone::Drag, "{s} {y}");
            }
            // every point left of the end, on the targets' rows, is a symbol's: none is the strip
            let mut x = 4.0 * s;
            while x < end {
                assert!(
                    matches!(l.zone(x, 14.0 * s), Zone::Target(t) if t.symbol().is_some()),
                    "{s}: {x}"
                );
                x += 0.5;
            }
            // below the targets, in the strip still: the strip's
            assert_eq!(l.zone(74.0 * s, 30.0 * s), Zone::Drag, "{s}");
            // a page has no strip
            let web = layout(Host::Browser, s, false, false);
            assert_eq!(web.zone(end, 14.0 * s), Zone::Content, "{s}");
        }
    }

    #[test]
    fn the_smallest_window_keeps_the_buttons_clear_of_the_symbols() {
        // 89 + 3 x 46 = 227 at scale 1: the smallest window is wider, at every scale
        assert!(MIN_SIZE_PX.0 >= SYMBOLS_END_X_PX + 3.0 * BUTTON_WIDTH_PX);
        assert!(MIN_SIZE_PX.1 >= BUTTON_HEIGHT_PX);
        let mut s: f64 = 1.0;
        while s <= 4.0 {
            let size = (
                (MIN_SIZE_PX.0 * s).ceil() as u32,
                (MIN_SIZE_PX.1 * s).ceil() as u32,
            );
            let l = Layout {
                size,
                scale: s,
                controls: true,
                ..Layout::new(Host::Native)
            };
            let minimise = l.button(Button::Minimise);
            let end = l.symbol(Symbol::Cross).target().2;
            assert!(
                minimise.left >= end,
                "{s}: minimise at {} < {end}",
                minimise.left
            );
            // and a click by the last target is the X's, one past it the button's or the strip's
            assert_eq!(
                l.zone(end - 0.5, 14.0 * s),
                Zone::Target(Target::Cross),
                "{s}"
            );
            assert_ne!(
                l.zone(minimise.left, 14.0 * s),
                Zone::Target(Target::Cross),
                "{s}"
            );
            s += 0.25;
        }
    }

    #[test]
    fn the_buttons_are_46_by_32_flush_top_right_in_windows_order() {
        assert_eq!(button_size(1.0), (46.0, 32.0));
        assert_eq!(button_size(1.25), (58.0, 40.0));
        assert_eq!(button_size(2.0), (92.0, 64.0));
        assert_eq!(button_size(f64::NAN), (46.0, 32.0));
        for s in SCALES {
            let l = layout(Host::Native, s, true, false);
            let w = f64::from(l.size.0);
            let (bw, bh) = button_size(s);
            let [min, max, close] = Button::ALL.map(|b| l.button(b));
            assert_eq!(close.right, w, "{s}: flush right");
            for b in [min, max, close] {
                assert_eq!((b.top, b.width(), b.height()), (0.0, bw, bh), "{s}: {b:?}");
                assert_eq!(b.left.fract(), 0.0, "{s}: on a pixel edge");
            }
            // side by side, left to right: minimise, maximise, close, no gap and no overlap
            assert_eq!(min.right, max.left);
            assert_eq!(max.right, close.left);
            assert!(!min.overlaps(&max) && !max.overlaps(&close) && !min.overlaps(&close));
        }
        // at scale 1 on a 1280 px surface: 1142, 1188, 1234
        let l = layout(Host::Native, 1.0, true, false);
        assert_eq!(l.button(Button::Minimise).left, 1142.0);
        assert_eq!(l.button(Button::Maximise).left, 1188.0);
        assert_eq!(l.button(Button::Close).left, 1234.0);
    }

    #[test]
    fn no_text_is_ever_under_a_button_at_any_scale() {
        let mut s: f64 = 0.5;
        while s <= 4.0 {
            let (_, h) = button_size(s);
            assert!(
                h <= f64::from(text_top_px(s)),
                "{s}: {h} > {}",
                text_top_px(s)
            );
            assert!(
                h <= f64::from(crate::grid::margins(s).top),
                "{s}: the grid's top margin"
            );
            s += 0.05;
        }
    }

    #[test]
    fn each_glyph_is_10_px_of_1_px_strokes_centred_in_its_button() {
        for (s, side, stroke) in [(1.0, 10.0, 1.0), (1.25, 13.0, 1.0), (2.0, 20.0, 2.0)] {
            let l = layout(Host::Native, s, true, false);
            for b in Button::ALL {
                let (bx, g) = (l.button(b), l.glyph(b));
                assert_eq!((g.side, g.stroke), (side, stroke), "{s} {b:?}");
                assert_eq!(
                    (g.left.fract(), g.top.fract()),
                    (0.0, 0.0),
                    "{s}: whole pixels"
                );
                // centred, to the pixel
                let (left, right) = (g.left - bx.left, bx.right - (g.left + g.side));
                let (top, bottom) = (g.top - bx.top, bx.bottom - (g.top + g.side));
                assert!((left - right).abs() <= 1.0, "{s} {b:?}: {left} {right}");
                assert!((top - bottom).abs() <= 1.0, "{s} {b:?}: {top} {bottom}");
                assert!(left > 0.0 && top > 0.0 && right > 0.0 && bottom > 0.0);
                assert!((g.radius - s).abs() < 1e-9);
            }
        }
        // at scale 1: 18 px in from the button's left, 11 down (Windows 11's)
        let l = layout(Host::Native, 1.0, true, false);
        let g = l.glyph(Button::Close);
        assert_eq!((g.left - l.button(Button::Close).left, g.top), (18.0, 11.0));
        assert_eq!(
            glyph(Button::Close, false, l.button(Button::Close), 2.0).offset,
            4.0
        );
    }

    #[test]
    fn maximise_shows_restore_while_maximised_or_full_screen_and_nothing_else_changes() {
        assert_eq!(shape(Button::Maximise, false), Shape::Maximise);
        assert_eq!(shape(Button::Maximise, true), Shape::Restore);
        for restore in [false, true] {
            assert_eq!(shape(Button::Minimise, restore), Shape::Minimise);
            assert_eq!(shape(Button::Close, restore), Shape::Close);
        }
        let l = layout(Host::Browser, 1.0, true, true);
        assert_eq!(l.glyph(Button::Maximise).shape, Shape::Restore);
    }

    #[test]
    fn the_names_of_the_buttons_are_read_in_either_spelling() {
        for b in Button::ALL {
            assert_eq!(Button::parse(b.name()), Some(b));
        }
        assert_eq!(Button::parse("Minimize"), Some(Button::Minimise));
        assert_eq!(Button::parse(" maximize "), Some(Button::Maximise));
        assert_eq!(Button::parse("restore"), None);
        assert_eq!(Button::parse(""), None);
    }

    #[test]
    fn in_a_browser_only_maximise_is_enabled_natively_all_three() {
        for b in Button::ALL {
            assert!(Host::Native.enabled(b));
        }
        assert!(Host::Browser.enabled(Button::Maximise));
        assert!(!Host::Browser.enabled(Button::Minimise));
        assert!(!Host::Browser.enabled(Button::Close));
        assert!(Host::Native.moves() && !Host::Browser.moves());
    }

    #[test]
    fn the_border_resizes_from_each_edge_and_corner_natively_while_not_maximised() {
        for s in SCALES {
            let l = layout(Host::Native, s, false, false);
            let (w, h) = (f64::from(l.size.0), f64::from(l.size.1));
            let b = 4.0 * s;
            let at = |x: f64, y: f64| l.zone(x, y);
            assert_eq!(at(w / 2.0, 0.0), Zone::Resize(Edge::North), "{s}");
            assert_eq!(at(w / 2.0, b - 0.5), Zone::Resize(Edge::North), "{s}");
            assert_eq!(at(w / 2.0, h - 1.0), Zone::Resize(Edge::South), "{s}");
            assert_eq!(at(0.0, h / 2.0), Zone::Resize(Edge::West), "{s}");
            assert_eq!(at(w - 1.0, h / 2.0), Zone::Resize(Edge::East), "{s}");
            assert_eq!(at(0.0, 0.0), Zone::Resize(Edge::NorthWest), "{s}");
            assert_eq!(at(w - 1.0, 0.0), Zone::Resize(Edge::NorthEast), "{s}");
            assert_eq!(at(0.0, h - 1.0), Zone::Resize(Edge::SouthWest), "{s}");
            assert_eq!(at(w - 1.0, h - 1.0), Zone::Resize(Edge::SouthEast), "{s}");
            // along an edge near a corner: diagonal; further along: straight
            assert_eq!(at(11.0 * s, 0.0), Zone::Resize(Edge::NorthWest), "{s}");
            assert_eq!(at(0.0, 11.0 * s), Zone::Resize(Edge::NorthWest), "{s}");
            assert_eq!(at(13.0 * s, h - 1.0), Zone::Resize(Edge::South), "{s}");
            assert_eq!(at(w - 1.0, 13.0 * s), Zone::Resize(Edge::East), "{s}");
            // just inside the border: not
            assert!(!matches!(at(w / 2.0, b + 0.5), Zone::Resize(_)), "{s}");
            assert!(!matches!(at(b + 0.5, h / 2.0), Zone::Resize(_)), "{s}");
            assert_eq!(at(w / 2.0, h / 2.0), Zone::Content, "{s}");
            // off the surface: nothing
            assert_eq!(at(-1.0, h / 2.0), Zone::Content);
            assert_eq!(at(w, h / 2.0), Zone::Content);
            // maximised, or in a browser: no border at all
            for other in [
                layout(Host::Native, s, false, true),
                layout(Host::Browser, s, false, false),
            ] {
                for (x, y) in [(0.0, 0.0), (w / 2.0, h - 1.0), (w - 1.0, h / 2.0)] {
                    assert!(
                        !matches!(other.zone(x, y), Zone::Resize(_)),
                        "{s} {other:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_top_strip_moves_the_window_outside_the_dots_and_the_buttons() {
        for s in SCALES {
            for controls in [false, true] {
                let l = layout(Host::Native, s, controls, false);
                let w = f64::from(l.size.0);
                // between the green dot and the buttons
                assert_eq!(l.zone(w / 2.0, 10.0 * s), Zone::Drag, "{s}");
                assert_eq!(l.zone(w / 2.0, 31.5 * s), Zone::Drag, "{s}");
                assert_eq!(l.zone(w / 2.0, 32.0 * s), Zone::Content, "{s}: below it");
                assert_eq!(l.zone(14.0 * s, 14.0 * s), Zone::Target(Target::Red));
                assert_eq!(l.zone(34.0 * s, 14.0 * s), Zone::Target(Target::Green));
                // under the targets, in the strip still
                assert_eq!(l.zone(14.0 * s, 30.0 * s), Zone::Drag, "{s}");
                // where the buttons are: theirs when shown, the strip's when hidden
                let close = mid(l.button(Button::Close));
                let want = if controls {
                    Zone::Target(Target::Button(Button::Close))
                } else {
                    Zone::Drag
                };
                assert_eq!(l.zone(close.0, close.1), want, "{s} {controls}");
            }
            // a browser's page is not moved by its strip
            let web = layout(Host::Browser, s, false, false);
            assert_eq!(web.zone(500.0 * s, 10.0 * s), Zone::Content);
            assert_eq!(web.zone(0.0, 0.0), Zone::Target(Target::Red), "{s}");
        }
    }

    #[test]
    fn no_two_targets_overlap_and_nothing_drawn_is_in_the_border() {
        for s in SCALES {
            for host in [Host::Native, Host::Browser] {
                let mut l = layout(host, s, true, false);
                // the smallest window too
                for size in [
                    l.size,
                    (
                        (MIN_SIZE_PX.0 * s).ceil() as u32,
                        (MIN_SIZE_PX.1 * s).ceil() as u32,
                    ),
                ] {
                    l.size = size;
                    let bounds = |c: Circle| {
                        let (left, top, right, bottom) = c.target();
                        Bounds {
                            left,
                            top,
                            right,
                            bottom,
                        }
                    };
                    let mut parts: Vec<Bounds> =
                        Symbol::ALL.map(|sym| bounds(l.symbol(sym))).to_vec();
                    parts.extend(Button::ALL.map(|b| l.button(b)));
                    for (i, a) in parts.iter().enumerate() {
                        for b in &parts[i + 1..] {
                            assert!(!a.overlaps(b), "{s} {size:?}: {a:?} and {b:?}");
                        }
                    }
                    // the symbols' boxes and the glyphs are never in the resizing border
                    for c in Symbol::ALL.map(|sym| l.symbol(sym)) {
                        for (x, y) in [(c.x - c.r, c.y), (c.x, c.y - c.r), (c.x + c.r - 0.01, c.y)]
                        {
                            assert!(l.edge(x, y).is_none(), "{s}: {x},{y}");
                        }
                    }
                    for b in Button::ALL {
                        let g = l.glyph(b).bounds();
                        for (x, y) in [
                            (g.left, g.top),
                            (g.right - 0.01, g.top),
                            (g.left, g.bottom - 0.01),
                            (g.right - 0.01, g.bottom - 0.01),
                        ] {
                            assert_eq!(l.zone(x, y), Zone::Target(Target::Button(b)), "{s}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_click_on_the_red_circle_shows_or_hides_the_text_at_every_scale() {
        for s in [1.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
            for host in [Host::Native, Host::Browser] {
                let mut p = pointer(host, s, false);
                let c = circle(s);
                // on the circle, in its target's corner by the split, low in its target
                for at in [(c.x, c.y), (23.5 * s, 28.5 * s), (c.x, 5.0 * s)] {
                    p.moved(at.0, at.1);
                    p.pressed(0.0);
                    assert!(p.held(), "{s} {at:?}");
                    let up = p.released();
                    assert_eq!(up.action, Some(Action::ToggleOverlay), "{s} {at:?}");
                    assert!(!p.held());
                }
                // past the target (natively the top strip there), on the text's first row, far
                // away
                for at in [
                    (c.x, 29.0 * s + 1.0),
                    (c.x, f64::from(text_top_px(s)) + 2.0),
                    (500.0 * s, 300.0 * s),
                ] {
                    let want = (host.moves() && at.1 < 32.0 * s).then_some(Action::Drag);
                    assert_eq!(click(&mut p, at, 0.0), want, "{s} {at:?}");
                }
            }
        }
    }

    #[test]
    fn a_click_on_the_green_dot_shows_or_hides_the_controls() {
        for s in SCALES {
            for host in [Host::Native, Host::Browser] {
                let mut p = pointer(host, s, SHOWN_AT_START);
                assert!(!p.controls(), "hidden at start");
                assert_eq!(p.chrome(false), Chrome::at_start(false, host));
                let g = green(s);
                p.moved(g.x, g.y);
                p.pressed(0.0);
                let up = p.released();
                assert_eq!(up.action, Some(Action::ToggleControls), "{s}");
                assert!(up.redraw, "{s}: the dot green, the buttons drawn");
                assert!(p.controls() && p.chrome(false).controls);
                // in its target past the circle, by the split
                assert_eq!(
                    click(&mut p, (24.0 * s, 5.0 * s), 0.0),
                    Some(Action::ToggleControls)
                );
                assert!(!p.controls());
                assert!(!p.chrome(true).controls && p.chrome(true).overlay);
            }
        }
    }

    #[test]
    fn the_pointer_shows_the_hand_on_the_dots_and_the_arrow_on_the_buttons() {
        for s in SCALES {
            let mut p = pointer(Host::Native, s, true);
            let l = *p.layout();
            assert_eq!(
                p.moved(500.0 * s, 300.0 * s).cursor,
                None,
                "the arrow already"
            );
            assert_eq!(p.moved(14.0 * s, 14.0 * s).cursor, Some(Cursor::Hand));
            // from the red target to the green one: the hand stays
            assert_eq!(p.moved(34.0 * s, 14.0 * s).cursor, None);
            assert_eq!(p.moved(34.0 * s, 15.0 * s).cursor, None);
            let close = mid(l.button(Button::Close));
            assert_eq!(p.moved(close.0, close.1).cursor, Some(Cursor::Default));
            assert_eq!(
                p.moved(f64::from(l.size.0) - 1.0, 0.0).cursor,
                Some(Cursor::Resize(Edge::NorthEast))
            );
            assert_eq!(
                p.moved(0.0, f64::from(l.size.1) / 2.0).cursor,
                Some(Cursor::Resize(Edge::West))
            );
            assert_eq!(
                p.moved(1.0, f64::from(l.size.1) / 2.0).cursor,
                None,
                "the same edge"
            );
            assert_eq!(
                p.moved(f64::from(l.size.0) / 2.0, f64::from(l.size.1) - 1.0)
                    .cursor,
                Some(Cursor::Resize(Edge::South))
            );
            p.moved(14.0 * s, 14.0 * s);
            assert_eq!(p.left().cursor, Some(Cursor::Default));
            assert_eq!(p.left().cursor, None);
        }
    }

    #[test]
    fn a_button_lights_under_the_pointer_and_darkens_while_pressed_on_it() {
        for s in SCALES {
            let mut p = pointer(Host::Native, s, true);
            let l = *p.layout();
            assert!(Button::ALL.iter().all(|b| p.look(*b) == Look::Rest));
            for b in Button::ALL {
                let (x, y) = mid(l.button(b));
                let on = p.moved(x, y);
                assert!(on.redraw, "{s} {b:?}");
                assert_eq!(p.look(b), Look::Hover);
                assert!(
                    Button::ALL
                        .iter()
                        .filter(|o| **o != b)
                        .all(|o| p.look(*o) == Look::Rest)
                );
                assert!(!p.moved(x + 1.0, y).redraw, "{s}: the same look");
                let down = p.pressed(0.0);
                assert!(down.redraw && down.action.is_none(), "{s} {b:?}");
                assert_eq!(p.look(b), Look::Pressed);
                // slid off: at rest, and no hover elsewhere while the press is held
                let off = mid(l.button(Button::ALL[(b.index() + 1) % 3]));
                p.moved(off.0, off.1);
                assert!(Button::ALL.iter().all(|o| p.look(*o) == Look::Rest), "{s}");
                // back on it: pressed again; released on it: it acts
                p.moved(x, y);
                assert_eq!(p.look(b), Look::Pressed);
                let up = p.released();
                let want = match b {
                    Button::Minimise => Action::Minimise,
                    Button::Maximise => Action::MaximiseRestore,
                    Button::Close => Action::Close,
                };
                assert_eq!(up.action, Some(want), "{s} {b:?}");
                assert!(up.redraw);
                assert_eq!(p.look(b), Look::Hover);
                // pressed on it, released off it: nothing
                p.pressed(0.0);
                p.moved(500.0 * s, 300.0 * s);
                assert_eq!(p.released().action, None, "{s} {b:?}");
                // pressed elsewhere, released on it: nothing
                p.pressed(0.0);
                p.moved(x, y);
                assert_eq!(p.released().action, None, "{s} {b:?}");
            }
        }
    }

    #[test]
    fn in_a_browser_maximise_works_and_minimise_and_close_do_nothing() {
        for s in SCALES {
            let mut p = pointer(Host::Browser, s, true);
            let l = *p.layout();
            for b in [Button::Minimise, Button::Close] {
                let at = mid(l.button(b));
                let hover = p.moved(at.0, at.1);
                assert!(!hover.redraw, "{s} {b:?}: no hover");
                assert_eq!(p.look(b), Look::Disabled);
                let down = p.pressed(0.0);
                assert!(!p.held() && down.action.is_none() && !down.redraw);
                let up = p.released();
                assert_eq!(up, Outcome::default(), "{s} {b:?}");
                assert_eq!(p.look(b), Look::Disabled);
                p.touch_started(1, at.0, at.1);
                assert!(!p.held());
                assert_eq!(p.touch_ended(1, at.0, at.1).action, None);
            }
            let at = mid(l.button(Button::Maximise));
            assert!(p.moved(at.0, at.1).redraw);
            assert_eq!(p.look(Button::Maximise), Look::Hover);
            assert_eq!(click(&mut p, at, 0.0), Some(Action::MaximiseRestore));
            // the browser went full screen: the restore glyph
            assert!(p.set_restore(true).redraw);
            assert!(p.chrome(false).restore);
            assert_eq!(p.layout().glyph(Button::Maximise).shape, Shape::Restore);
            assert_eq!(click(&mut p, at, 0.0), Some(Action::MaximiseRestore));
            // and nothing moves the page: no strip, no border
            assert_eq!(click(&mut p, (500.0 * s, 5.0 * s), 0.0), None);
            assert_eq!(click(&mut p, (0.0, 300.0 * s), 0.0), None);
        }
    }

    #[test]
    fn a_hidden_control_is_not_there() {
        let mut p = pointer(Host::Native, 1.0, false);
        let at = mid(p.layout().button(Button::Close));
        let on = p.moved(at.0, at.1);
        assert!(!on.redraw);
        assert_eq!(p.zone(), Zone::Drag);
        assert_eq!(p.pressed(0.0).action, Some(Action::Drag));
        assert_eq!(p.released().action, None);
        // shown by the green dot under a still pointer: lit at once; hidden again: gone
        p.moved(34.0, 14.0);
        p.pressed(1000.0);
        p.released();
        let back = p.moved(at.0, at.1);
        assert!(back.redraw);
        assert_eq!(p.look(Button::Close), Look::Hover);
        p.moved(34.0, 14.0);
        assert_eq!(
            click(&mut p, (34.0, 14.0), 2000.0),
            Some(Action::ToggleControls)
        );
        assert!(!p.chrome(false).controls);
    }

    #[test]
    fn a_press_on_the_strip_moves_the_window_and_a_double_click_maximises() {
        for s in SCALES {
            let mut p = pointer(Host::Native, s, false);
            let at = (600.0 * s, 10.0 * s);
            p.moved(at.0, at.1);
            assert_eq!(p.pressed(1000.0).action, Some(Action::Drag));
            assert_eq!(p.released().action, None);
            // the second press within the time and the square: maximise or restore, no drag
            p.moved(at.0 + 1.5 * s, at.1 - 1.5 * s);
            assert_eq!(p.pressed(1400.0).action, Some(Action::MaximiseRestore));
            p.released();
            // a third press starts again: a drag
            assert_eq!(p.pressed(1500.0).action, Some(Action::Drag));
            // too late
            assert_eq!(p.pressed(2001.0).action, Some(Action::Drag));
            assert_eq!(p.pressed(2501.0).action, Some(Action::MaximiseRestore));
            // too far
            p.moved(at.0, at.1);
            assert_eq!(p.pressed(3000.0).action, Some(Action::Drag));
            p.moved(at.0 + 2.5 * s, at.1);
            assert_eq!(p.pressed(3100.0).action, Some(Action::Drag));
            // a press elsewhere between the two
            p.moved(at.0, at.1);
            assert_eq!(p.pressed(4000.0).action, Some(Action::Drag));
            p.moved(500.0 * s, 300.0 * s);
            p.pressed(4100.0);
            p.moved(at.0, at.1);
            assert_eq!(p.pressed(4200.0).action, Some(Action::Drag));
            // a clock that went back is no double click
            assert_eq!(p.pressed(4100.0).action, Some(Action::Drag));
            // the OS's own setting
            let mut slow = Pointer::new(
                layout(Host::Native, s, false, false),
                DoubleClick::from_os(900, 4, 4),
            );
            slow.moved(at.0, at.1);
            slow.pressed(0.0);
            assert_eq!(slow.pressed(800.0).action, Some(Action::MaximiseRestore));
            // the width across and the height down, each its own (SM_CXDOUBLECLK, SM_CYDOUBLECLK)
            let tall = DoubleClick::from_os(500, 4, 12);
            for (dx, dy, double) in [
                (0.0, 5.5, true),
                (0.0, -5.0, true),
                (0.0, 6.5, false),
                (2.0, 0.0, true),
                (2.5, 0.0, false),
            ] {
                let mut p = Pointer::new(layout(Host::Native, s, false, false), tall);
                p.moved(at.0, at.1);
                p.pressed(0.0);
                p.moved(at.0 + dx * s, at.1 + dy * s);
                let want = if double {
                    Action::MaximiseRestore
                } else {
                    Action::Drag
                };
                assert_eq!(p.pressed(100.0).action, Some(want), "{s} {dx},{dy}");
            }
        }
    }

    #[test]
    fn the_os_s_double_click_setting_is_taken_where_it_reads_one() {
        assert_eq!(DoubleClick::from_os(0, 0, 0), DoubleClick::default());
        assert_eq!(DoubleClick::from_os(0, -1, -4), DoubleClick::default());
        assert_eq!(
            DoubleClick::from_os(700, 6, 10),
            DoubleClick {
                ms: 700.0,
                px: 6.0,
                py: 10.0
            }
        );
        let d = DoubleClick::from_os(0, 8, 0);
        assert_eq!((d.ms, d.px, d.py), (DOUBLE_CLICK_MS, 8.0, DOUBLE_CLICK_PX));
        let d = DoubleClick::from_os(400, 0, 9);
        assert_eq!((d.ms, d.px, d.py), (400.0, DOUBLE_CLICK_PX, 9.0));
    }

    #[test]
    fn two_presses_on_the_strip_are_compared_where_they_are_on_the_screen() {
        for s in SCALES {
            let mut p = pointer(Host::Native, s, false);
            let at = (600.0 * s, 10.0 * s);
            let origin = (300.0, 200.0);
            p.window_at(origin.0, origin.1);
            // a press on the strip drags the window along under the pointer: the pointer is where
            // it was in the window's own pixels when the button is let go, 200 px across the screen
            p.moved(at.0, at.1);
            assert_eq!(p.pressed(0.0).action, Some(Action::Drag));
            for dx in [50.0, 120.0, 200.0] {
                assert_eq!(p.window_at(origin.0 + dx, origin.1), Outcome::default());
            }
            assert_eq!(p.released().action, None);
            // pressed again where it let go, soon after: another drag, not a maximise
            assert_eq!(p.pressed(400.0).action, Some(Action::Drag));
            // and that press is the first of a double click again, if the window stays
            p.released();
            assert_eq!(p.pressed(700.0).action, Some(Action::MaximiseRestore));
            p.released();
            // a move between a press and its second press, without the pointer's own move
            assert_eq!(p.pressed(2000.0).action, Some(Action::Drag));
            p.released();
            p.window_at(origin.0 + 200.0, origin.1 + 40.0);
            assert_eq!(p.pressed(2100.0).action, Some(Action::Drag));
            p.released();
            // the first click wobbled a pixel while held: the OS's move loop, started at the press,
            // moved the window that pixel and the pointer stayed put in it; Windows sees the two
            // clicks a pixel apart on the screen, a double click, and so does Xiu
            for (wx, wy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (1.0, -1.0)] {
                let mut w = pointer(Host::Native, s, false);
                w.window_at(origin.0, origin.1);
                w.moved(at.0, at.1);
                assert_eq!(w.pressed(5000.0).action, Some(Action::Drag), "{s}");
                w.window_at(origin.0 + wx, origin.1 + wy);
                w.released();
                assert_eq!(
                    w.pressed(5300.0).action,
                    Some(Action::MaximiseRestore),
                    "{s}: a wobble of {wx},{wy}"
                );
            }
            // the window's move and the pointer's own in the window add up: a pixel each way is
            // two on the screen, beyond the default square's half (2 px), two the other way none
            let mut w = pointer(Host::Native, s, false);
            w.window_at(origin.0, origin.1);
            w.moved(at.0, at.1);
            w.pressed(0.0);
            w.window_at(origin.0 + 1.5 * s, origin.1);
            w.moved(at.0 + 1.5 * s, at.1);
            assert_eq!(
                w.pressed(100.0).action,
                Some(Action::Drag),
                "{s}: 3 px apart"
            );
            let mut w = pointer(Host::Native, s, false);
            w.window_at(origin.0, origin.1);
            w.moved(at.0, at.1);
            w.pressed(0.0);
            w.window_at(origin.0 + 2.0 * s, origin.1);
            w.moved(at.0 - 2.0 * s, at.1);
            assert_eq!(
                w.pressed(100.0).action,
                Some(Action::MaximiseRestore),
                "{s}: the same place"
            );
            // a move does nothing else: no redraw, no cursor, the buttons as they were
            let mut q = pointer(Host::Native, s, true);
            let close = mid(q.layout().button(Button::Close));
            q.moved(close.0, close.1);
            let before = q.chrome(true);
            assert_eq!(q.window_at(-1200.0, 35.0), Outcome::default());
            assert_eq!(q.chrome(true), before);
            assert_eq!(q.zone(), Zone::Target(Target::Button(Button::Close)));
            assert_eq!(click(&mut q, close, 3000.0), Some(Action::Close));
        }
    }

    #[test]
    fn where_a_page_cannot_go_full_screen_maximise_is_disabled_too() {
        for s in SCALES {
            let mut p = pointer(Host::Browser, s, true);
            let at = mid(p.layout().button(Button::Maximise));
            p.moved(at.0, at.1);
            assert_eq!(p.look(Button::Maximise), Look::Hover);
            let off = p.set_maximise(false);
            assert!(off.redraw, "{s}: drawn disabled at once");
            assert!(!p.layout().usable(Button::Maximise));
            assert_eq!(p.look(Button::Maximise), Look::Disabled);
            assert_eq!(
                p.chrome(false).looks,
                [Look::Disabled, Look::Disabled, Look::Disabled]
            );
            assert!(!p.layout().enabled(Target::Button(Button::Maximise)));
            assert_eq!(click(&mut p, at, 0.0), None);
            assert!(!p.held());
            p.touch_started(1, at.0, at.1);
            assert!(!p.held());
            assert_eq!(p.touch_ended(1, at.0, at.1).action, None);
            // the green dot still shows and hides the controls
            assert_eq!(
                click(&mut p, (34.0 * s, 14.0 * s), 0.0),
                Some(Action::ToggleControls)
            );
            // allowed again (a page moved out of its iframe never is, but the rule is one way)
            let mut q = pointer(Host::Browser, s, true);
            q.set_maximise(false);
            assert!(q.set_maximise(true).redraw);
            assert_eq!(q.look(Button::Maximise), Look::Rest);
            assert_eq!(click(&mut q, at, 0.0), Some(Action::MaximiseRestore));
            // natively the flag is never cleared, and it is on as Xiu starts
            assert!(Layout::new(Host::Native).maximise && Layout::new(Host::Browser).maximise);
        }
    }

    #[test]
    fn a_press_on_the_border_resizes_and_a_maximised_window_has_none() {
        for s in SCALES {
            let mut p = pointer(Host::Native, s, true);
            let (w, h) = (f64::from(p.layout().size.0), f64::from(p.layout().size.1));
            p.moved(w - 1.0, h - 1.0);
            assert_eq!(p.pressed(0.0).action, Some(Action::Resize(Edge::SouthEast)));
            assert_eq!(p.released().action, None);
            p.moved(w - 1.0, 1.0);
            assert_eq!(p.pressed(0.0).action, Some(Action::Resize(Edge::NorthEast)));
            // maximised: the corner is close's (Windows'), its cursor the arrow
            let out = p.set_restore(true);
            assert_eq!(out.cursor, Some(Cursor::Default), "{s}");
            assert!(out.redraw, "{s}: the restore glyph, close lit");
            assert_eq!(p.zone(), Zone::Target(Target::Button(Button::Close)));
            p.pressed(0.0);
            assert_eq!(p.released().action, Some(Action::Close));
            assert!(p.chrome(false).restore);
            let back = p.set_restore(false);
            assert_eq!(back.cursor, Some(Cursor::Resize(Edge::NorthEast)));
        }
    }

    #[test]
    fn a_resize_or_a_new_scale_moves_the_targets_under_a_still_pointer() {
        let mut p = pointer(Host::Native, 1.0, true);
        let close = mid(p.layout().button(Button::Close));
        p.moved(close.0, close.1);
        assert_eq!(p.look(Button::Close), Look::Hover);
        // wider: close moved right, away from the pointer
        let out = p.set_size((SIZE.0 + 200, SIZE.1));
        assert!(out.redraw);
        assert_eq!(p.look(Button::Close), Look::Rest);
        assert_eq!(p.zone(), Zone::Drag);
        // a scale of 2 makes the red target reach 48,58: a still pointer at 30,40 lands on it
        let mut q = pointer(Host::Browser, 1.0, false);
        q.moved(30.0, 40.0);
        assert_eq!(q.zone(), Zone::Content);
        assert_eq!(q.set_scale(2.0).cursor, Some(Cursor::Hand));
        assert_eq!(q.zone(), Zone::Target(Target::Red));
        assert_eq!(q.set_scale(f64::NAN).cursor, Some(Cursor::Default));
    }

    #[test]
    fn a_press_before_the_mouse_moved_or_with_another_button_held_is_nowhere() {
        let mut fresh = pointer(Host::Native, 1.0, true);
        assert_eq!(fresh.pressed(0.0), Outcome::default());
        assert!(!fresh.held());
        assert_eq!(fresh.released(), Outcome::default());
        // pressed on a target, the mouse left the surface, came back and was released on it
        let mut p = pointer(Host::Native, 1.0, true);
        p.moved(14.0, 14.0);
        p.pressed(0.0);
        p.left();
        p.moved(14.0, 14.0);
        assert_eq!(p.released().action, None);
    }

    #[test]
    fn a_tap_acts_on_its_target_one_finger_at_a_time_and_never_moves_the_window() {
        for s in SCALES {
            let mut p = pointer(Host::Native, s, true);
            let l = *p.layout();
            let red = circle(s);
            // past the circle's edge, in the target: a finger hits, as the mouse does
            let (x, y) = (red.x + red.r + 2.0 * s, red.y);
            p.touch_started(1, x, y);
            assert!(p.held(), "{s}");
            // a second finger on the green dot is not followed: its lift does nothing
            p.touch_started(2, 34.0 * s, 14.0 * s);
            assert_eq!(p.touch_ended(2, 34.0 * s, 14.0 * s).action, None);
            assert_eq!(
                p.touch_ended(1, red.x, red.y).action,
                Some(Action::ToggleOverlay)
            );
            assert!(!p.held());
            // a button: pressed while the finger is on it
            let close = mid(l.button(Button::Close));
            let down = p.touch_started(3, close.0, close.1);
            assert!(down.redraw && p.look(Button::Close) == Look::Pressed, "{s}");
            assert_eq!(
                p.touch_ended(3, close.0, close.1).action,
                Some(Action::Close)
            );
            // a tap whose finger slid off its target
            p.touch_started(4, red.x, red.y);
            assert_eq!(p.touch_ended(4, 29.0 * s, red.y).action, None, "{s}");
            // the strip and the border: a finger does not move or resize the window
            for (tx, ty) in [(600.0 * s, 10.0 * s), (0.0, 300.0 * s)] {
                assert_eq!(p.touch_started(5, tx, ty), Outcome::default());
                assert!(!p.held());
                assert_eq!(p.touch_ended(5, tx, ty), Outcome::default());
            }
            // a cancelled touch acts on nothing and frees the targets for the next
            p.touch_started(6, red.x, red.y);
            assert_eq!(p.touch_cancelled(6), Outcome::default());
            assert_eq!(p.touch_ended(6, red.x, red.y).action, None);
            p.touch_started(7, red.x, red.y);
            assert_eq!(
                p.touch_ended(7, red.x, red.y).action,
                Some(Action::ToggleOverlay)
            );
        }
    }

    #[test]
    fn the_chrome_looks_are_as_the_pointer_says_and_disabled_ones_stay_disabled() {
        use Look::*;
        let n = |hover, pressed| Chrome::new(true, true, false, Host::Native, hover, pressed);
        assert_eq!(n(None, None).looks, [Rest, Rest, Rest]);
        assert_eq!(n(Some(Button::Close), None).looks, [Rest, Rest, Hover]);
        assert_eq!(n(Some(Button::Minimise), None).looks, [Hover, Rest, Rest]);
        assert_eq!(
            n(Some(Button::Maximise), Some(Button::Maximise)).looks,
            [Rest, Pressed, Rest]
        );
        // a press held elsewhere: no hover
        assert_eq!(
            n(Some(Button::Close), Some(Button::Minimise)).looks,
            [Pressed, Rest, Rest]
        );
        let b = |hover, pressed| Chrome::new(false, true, true, Host::Browser, hover, pressed);
        assert_eq!(b(None, None).looks, [Disabled, Rest, Disabled]);
        assert_eq!(
            b(Some(Button::Close), None).looks,
            [Disabled, Rest, Disabled]
        );
        assert_eq!(
            b(Some(Button::Maximise), None).looks,
            [Disabled, Hover, Disabled]
        );
        assert_eq!(b(None, None).look(Button::Maximise), Rest);
        assert!(b(None, None).restore && !b(None, None).overlay);
        assert_eq!(
            Chrome::at_start(true, Host::Native),
            Chrome {
                overlay: true,
                controls: false,
                restore: false,
                looks: [Rest; 3],
                square: false,
                cross: false,
            }
        );
    }
}
