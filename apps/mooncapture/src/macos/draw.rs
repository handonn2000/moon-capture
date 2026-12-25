//! The small pictures: the moon, symbols of macOS, and simple views that draw themselves.

use std::{cell::Cell, f64::consts::PI};

use block2::RcBlock;
use mooncapture_core::ui::Sign;
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    rc::Retained, runtime::Bool,
};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityLevelIndicatorRole, NSAffineTransformNSAppKitAdditions,
    NSBezierPath, NSColor, NSCompositingOperation, NSFontWeight, NSFontWeightMedium,
    NSFontWeightSemibold, NSGraphicsContext, NSImage, NSImageCacheMode, NSImageSymbolConfiguration,
    NSLineJoinStyle, NSView,
};
use objc2_foundation::{NSAffineTransform, NSArray, NSNumber, NSPoint, NSRect, NSSize, NSString};

/// Everything here is drawn on a square of this size. The y axis points down.
const SQUARE: f64 = 700.0;

/// Middle and radius of a circle.
type Circle = (f64, f64, f64);

/// The moon, and the circle that is cut out of it to make a crescent.
const MOON: Circle = (350.0, 350.0, 330.0);
const SHADOW: Circle = (540.0, 260.0, 285.0);

/// The small sign inside the crescent, and the room around it.
const LIGHT: Circle = (542.0, 262.0, 140.0);
const GAP: f64 = 45.0;

/// A picture that is drawn again at every size, and in the colours of light or dark windows.
fn drawn(size: f64, draw: impl Fn() + 'static) -> Retained<NSImage> {
    let handler = RcBlock::new(move |_: NSRect| {
        let scale = NSAffineTransform::transform();
        scale.scaleBy(size / SQUARE);
        scale.concat();
        draw();
        Bool::YES
    });
    let size = NSSize::new(size, size);
    let image = NSImage::imageWithSize_flipped_drawingHandler(size, true, &handler);
    image.setCacheMode(NSImageCacheMode::Never);
    image
}

/// A picture that takes the colour of the words next to it.
fn template(size: f64, draw: impl Fn() + 'static) -> Retained<NSImage> {
    let image = drawn(size, draw);
    image.setTemplate(true);
    image
}

/// Adds a part of a circle to a path. The angles are in radians.
fn arc(path: &NSBezierPath, (x, y, radius): Circle, from: f64, to: f64) {
    // A curve is within 0.03 % of the circle for a quarter of it.
    let pieces = ((to - from).abs() / (PI / 2.0)).ceil().max(1.0);
    let step = (to - from) / pieces;
    let handle = 4.0 / 3.0 * (step / 4.0).tan() * radius;
    let mut at = from;
    while (to - at) * step.signum() > 1e-9 {
        let (start, end) = ((at.sin(), at.cos()), ((at + step).sin(), (at + step).cos()));
        let first = NSPoint::new(
            x + radius * start.1 - handle * start.0,
            y + radius * start.0 + handle * start.1,
        );
        let second =
            NSPoint::new(x + radius * end.1 + handle * end.0, y + radius * end.0 - handle * end.1);
        let point = NSPoint::new(x + radius * end.1, y + radius * end.0);
        path.curveToPoint_controlPoint1_controlPoint2(point, first, second);
        at += step;
    }
}

fn circle((x, y, radius): Circle) -> Retained<NSBezierPath> {
    let corner = NSPoint::new(x - radius, y - radius);
    let size = NSSize::new(2.0 * radius, 2.0 * radius);
    NSBezierPath::bezierPathWithOvalInRect(NSRect::new(corner, size))
}

/// The moon without what lies in the shadow.
fn crescent() -> Retained<NSBezierPath> {
    let ((mx, my, mr), (sx, sy, sr)) = (MOON, SHADOW);
    let distance = (sx - mx).hypot(sy - my);
    let direction = (sy - my).atan2(sx - mx);
    // The angle between the line through both middles and a point where the circles meet.
    let seen_from = |near: f64, far: f64| {
        ((distance.powi(2) + near.powi(2) - far.powi(2)) / (2.0 * distance * near)).acos()
    };
    let (moon, shadow) = (seen_from(mr, sr), seen_from(sr, mr));
    let path = NSBezierPath::bezierPath();
    let start = direction + moon;
    path.moveToPoint(NSPoint::new(mx + mr * start.cos(), my + mr * start.sin()));
    arc(&path, MOON, start, direction - moon + 2.0 * PI);
    arc(&path, SHADOW, direction + PI + shadow, direction + PI - shadow);
    path.closePath();
    path
}

/// The part of the moon that is lit. It grows from the right.
fn lit(part: f64, (x, y, radius): Circle) -> Retained<NSBezierPath> {
    const STEPS: i32 = 32;
    // A thin line can be seen from the start.
    let width = radius * (PI * part.clamp(0.12, 1.0)).cos();
    let path = NSBezierPath::bezierPath();
    path.moveToPoint(NSPoint::new(x, y - radius));
    arc(&path, (x, y, radius), -PI / 2.0, PI / 2.0);
    for step in 1..=STEPS {
        let angle = PI / 2.0 - PI * f64::from(step) / f64::from(STEPS);
        path.lineToPoint(NSPoint::new(x + width * angle.cos(), y + radius * angle.sin()));
    }
    path.closePath();
    path
}

/// Draws with a colour. A line around the shape makes its corners round.
fn paint(path: &NSBezierPath, color: &NSColor, line: f64) {
    color.set();
    path.fill();
    if line > 0.0 {
        path.setLineJoinStyle(NSLineJoinStyle::Round);
        path.setLineWidth(line);
        path.stroke();
    }
}

/// Removes what was drawn, so that the next shape stands free.
fn clear(path: &NSBezierPath, line: f64) {
    let Some(context) = NSGraphicsContext::currentContext() else { return };
    context.saveGraphicsState();
    context.setCompositingOperation(NSCompositingOperation::DestinationOut);
    paint(path, &NSColor::blackColor(), line);
    context.restoreGraphicsState();
}

/// The icon in the menu bar, and the one in the first line of the panel.
pub(super) fn moon(sign: Sign, size: f64) -> Retained<NSImage> {
    let (x, y, radius) = LIGHT;
    match sign {
        Sign::Recording => drawn(size, move || {
            paint(&crescent(), &NSColor::labelColor(), 0.0);
            clear(&circle((x, y, radius + GAP)), 0.0);
            paint(&circle(LIGHT), &NSColor::systemRedColor(), 0.0);
        }),
        Sign::Attention => drawn(size, move || {
            paint(&crescent(), &NSColor::labelColor(), 0.0);
            let triangle = NSBezierPath::bezierPath();
            triangle.moveToPoint(NSPoint::new(x, y - 0.85 * radius));
            triangle.lineToPoint(NSPoint::new(x + radius, y + 0.85 * radius));
            triangle.lineToPoint(NSPoint::new(x - radius, y + 0.85 * radius));
            triangle.closePath();
            clear(&triangle, 0.35 * radius + 2.0 * GAP);
            paint(&triangle, &NSColor::systemOrangeColor(), 0.35 * radius);
        }),
        Sign::Paused => template(size, move || {
            paint(&crescent(), &NSColor::blackColor(), 0.0);
            for left in [x - 90.0, x + 30.0] {
                let corner = NSPoint::new(left, y - 122.0);
                let bar = NSRect::new(corner, NSSize::new(64.0, 244.0));
                let bar = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(bar, 20.0, 20.0);
                paint(&bar, &NSColor::blackColor(), 0.0);
            }
        }),
        Sign::Moon(part) => template(size, move || {
            let (x, y, radius) = MOON;
            NSColor::blackColor().set();
            let ring = circle((x, y, radius - 24.0));
            ring.setLineWidth(48.0);
            ring.stroke();
            lit(f64::from(part), (x, y, radius - 24.0)).fill();
        }),
        _ => template(size, || paint(&crescent(), &NSColor::blackColor(), 0.0)),
    }
}

/// How bold a symbol is.
#[derive(Clone, Copy, Debug)]
pub(super) enum Weight {
    Medium,
    Semibold,
}

/// A symbol of macOS. All names that we use exist since macOS 15 or longer.
pub(super) fn symbol(name: &str, size: f64, weight: Weight) -> Retained<NSImage> {
    symbol_with(name, size, &shape(size, weight))
}

/// The size and the lines of a symbol.
fn shape(size: f64, weight: Weight) -> Retained<NSImageSymbolConfiguration> {
    // SAFETY: constants of AppKit.
    let weight: NSFontWeight = unsafe {
        match weight {
            Weight::Medium => NSFontWeightMedium,
            Weight::Semibold => NSFontWeightSemibold,
        }
    };
    NSImageSymbolConfiguration::configurationWithPointSize_weight(size, weight)
}

fn symbol_with(name: &str, size: f64, look: &NSImageSymbolConfiguration) -> Retained<NSImage> {
    let name = NSString::from_str(name);
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&name, None)
        .and_then(|image| image.imageWithSymbolConfiguration(look))
        .unwrap_or_else(|| NSImage::initWithSize(NSImage::alloc(), NSSize::new(size, size)))
}

/// A symbol in fixed colours.
fn colored(name: &str, size: f64, colors: &[Retained<NSColor>]) -> Retained<NSImage> {
    let colors = NSArray::from_retained_slice(colors);
    let palette = NSImageSymbolConfiguration::configurationWithPaletteColors(&colors);
    let look = shape(size, Weight::Medium).configurationByApplyingConfiguration(&palette);
    symbol_with(name, size, &look)
}

/// A white symbol on a coloured square with round corners, as in System Settings.
pub(super) fn badge(name: &'static str, color: Retained<NSColor>, size: f64) -> Retained<NSImage> {
    drawn(size, move || {
        let square = NSRect::new(NSPoint::ZERO, NSSize::new(SQUARE, SQUARE));
        let corner = 0.25 * SQUARE;
        let shape = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(square, corner, corner);
        paint(&shape, &color, 0.0);
        let symbol = colored(name, 0.52 * SQUARE, &[NSColor::whiteColor()]);
        let NSSize { width, height } = symbol.size();
        let corner = NSPoint::new((SQUARE - width) / 2.0, (SQUARE - height) / 2.0);
        // SAFETY: no hints are given.
        unsafe {
            symbol.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                NSRect::new(corner, symbol.size()),
                NSRect::ZERO,
                NSCompositingOperation::SourceOver,
                1.0,
                true,
                None,
            );
        }
    })
}

/// The picture of a card or of a row.
pub(super) fn sign(sign: Sign, size: f64) -> Retained<NSImage> {
    match sign {
        Sign::Attention => {
            let colors = [NSColor::whiteColor(), NSColor::systemOrangeColor()];
            colored("exclamationmark.triangle.fill", 0.8 * size, &colors)
        }
        Sign::Done => {
            let colors = [NSColor::whiteColor(), NSColor::systemGreenColor()];
            colored("checkmark.circle.fill", 0.85 * size, &colors)
        }
        Sign::Screen => badge("macbook", NSColor::systemBlueColor(), size),
        Sign::Microphone => badge("mic.fill", NSColor::systemPinkColor(), size),
        Sign::Speech => badge("text.alignleft", NSColor::systemIndigoColor(), size),
        sign => moon(sign, size),
    }
}

/// What a [`Plate`] looks like.
#[derive(Debug)]
pub(super) struct PlateLook {
    color: Retained<NSColor>,
    corner: f64,
}

define_class!(
    /// A calm area with round corners behind things that belong together.
    // SAFETY: NSView can be subclassed, and this class does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = PlateLook]
    #[derive(Debug)]
    pub(super) struct Plate;

    impl Plate {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let PlateLook { color, corner } = self.ivars();
            let shape = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                self.bounds(),
                *corner,
                *corner,
            );
            paint(&shape, color, 0.0);
        }
    }
);

impl Plate {
    pub(super) fn new(color: &NSColor, corner: f64, mtm: MainThreadMarker) -> Retained<Self> {
        let look = PlateLook { color: color.retain(), corner };
        let this = Self::alloc(mtm).set_ivars(look);
        // SAFETY: `init` of NSView takes nothing and gives the view back.
        unsafe { msg_send![super(this), init] }
    }
}

/// What a [`Bar`] shows.
#[derive(Debug)]
pub(super) struct BarState {
    level: Cell<f64>,
    color: Retained<NSColor>,
}

define_class!(
    /// Shows how loud something is.
    // SAFETY: NSView can be subclassed, and this class does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = BarState]
    #[derive(Debug)]
    pub(super) struct Bar;

    impl Bar {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let bounds = self.bounds();
            let corner = bounds.size.height / 2.0;
            let bar = |width: f64| {
                let rect = NSRect::new(bounds.origin, NSSize::new(width, bounds.size.height));
                NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, corner, corner)
            };
            paint(&bar(bounds.size.width), &NSColor::tertiarySystemFillColor(), 0.0);
            let width = self.ivars().level.get() * bounds.size.width;
            if width >= 1.0 {
                paint(&bar(width.max(bounds.size.height)), &self.ivars().color, 0.0);
            }
        }
    }
);

impl Bar {
    pub(super) fn new(color: Retained<NSColor>, mtm: MainThreadMarker) -> Retained<Self> {
        let state = BarState { level: Cell::new(0.0), color };
        let this = Self::alloc(mtm).set_ivars(state);
        // SAFETY: `init` of NSView takes nothing and gives the view back.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.setAccessibilityElement(true);
        // SAFETY: a constant of AppKit.
        this.setAccessibilityRole(Some(unsafe { NSAccessibilityLevelIndicatorRole }));
        this
    }

    /// Shows a loudness from 0 to 1.
    pub(super) fn set(&self, level: f32) {
        let level = f64::from(level.clamp(0.0, 1.0));
        if (self.ivars().level.replace(level) - level).abs() > 1e-3 {
            self.setNeedsDisplay(true);
            // SAFETY: the value of a level indicator is a number.
            unsafe { self.setAccessibilityValue(Some(&NSNumber::new_f64(level))) };
        }
    }

    pub(super) fn set_name(&self, name: &str) {
        self.setAccessibilityLabel(Some(&NSString::from_str(name)));
    }
}
