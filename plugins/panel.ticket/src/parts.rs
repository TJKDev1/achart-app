//! The parts of the ticket that take a press: where the panel draws each, and where `achart-ui` has it.
//!
//! The widgets stand one above the other, which nobody sees. A press on a part goes to them where they
//! have it.

use achart_plugin_account_view::pen::inset;
use achart_sdk::draw::input::Input;
use achart_sdk::draw::semantic::Node;
use achart_sdk::draw::{Point, Rect};
use achart_ui::Key;

/// A place outside every widget.
const NOWHERE: Point = Point {
    x: f32::MIN,
    y: f32::MIN,
};

/// A part that takes a press.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Part {
    /// The key of the widget, or of its option.
    pub(crate) key: Key,
    /// Where the panel draws it.
    pub(crate) place: Rect,
    /// For a field, how far right of the widget's the panel draws its text, and how far down.
    pub(crate) moved: Option<Point>,
}

/// The parts of the last View, the first of which gets a press where two overlap.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Parts {
    pub(crate) all: Vec<Part>,
    /// The widgets.
    pub(crate) root: Option<Node>,
}

impl Parts {
    /// The part at `point`.
    pub(crate) fn at(&self, point: Point) -> Option<Part> {
        let mut all = self.all.iter().copied();
        all.find(|part| contains(part.place, point))
    }

    /// Where the widgets have what the panel draws at `point`. While the user drags over the text of
    /// the field `held`, that is somewhere in its line, wherever the pointer is.
    fn in_widgets(&self, point: Point, held: Option<Key>) -> Point {
        let held = held.and_then(|key| self.all.iter().copied().find(|part| part.key == key));
        let part = held.or_else(|| self.at(point));
        let Some((part, rect)) = part.and_then(|part| Some((part, self.widget(part.key)?.rect)))
        else {
            return NOWHERE;
        };
        // Clear of its edges, where rounding could take it for the one beside it.
        let inside = inset(rect, 1.0);
        let Some(by) = part.moved else {
            return Point::new(inside.x, inside.y);
        };
        let x = point.x - by.x;
        // Left of a short text its field goes on, and so it does past the end of a widget that is
        // narrower. A drag past the field's edge scrolls its text.
        let x = if contains(part.place, point) {
            x.max(inside.x).min(inside.x + inside.width)
        } else {
            x
        };
        Point::new(x, inside.y)
    }

    /// The widget with `key`, or its option.
    pub(crate) fn widget(&self, key: Key) -> Option<&Node> {
        self.root.as_ref().and_then(|root| find(root, key))
    }

    /// Changes the widget with `key`, as a screen reader gets it.
    pub(crate) fn change(&mut self, key: Key, change: impl FnOnce(&mut Node)) {
        if let Some(node) = self.root.as_mut().and_then(|root| find_mut(root, key)) {
            change(node);
        }
    }

    /// `event` as the widgets get it.
    pub(crate) fn for_widgets(&self, event: &Input, held: Option<Key>) -> Input {
        let mut event = event.clone();
        let point = match &mut event {
            Input::Pointer(pointer) => &mut pointer.point,
            Input::Wheel(wheel) => &mut wheel.point,
            Input::Touch(touch) => &mut touch.point,
            Input::Key(_) => return event,
        };
        *point = self.in_widgets(*point, held);
        event
    }
}

fn contains(rect: Rect, point: Point) -> bool {
    (rect.x..rect.x + rect.width).contains(&point.x)
        && (rect.y..rect.y + rect.height).contains(&point.y)
}

fn find(tree: &Node, key: Key) -> Option<&Node> {
    if tree.id == key.0 {
        return Some(tree);
    }
    tree.children.iter().find_map(|child| find(child, key))
}

fn find_mut(tree: &mut Node, key: Key) -> Option<&mut Node> {
    if tree.id == key.0 {
        return Some(tree);
    }
    let mut children = tree.children.iter_mut();
    children.find_map(|child| find_mut(child, key))
}
