//! What agents read of the window's rows and cards, put in order after the
//! views have told it. An agent asks for a task by its name and clicks the
//! middle of what it finds. So a row stands before the circle on it, which
//! has the same name and would complete the task, and the middle of a row is
//! a place where a click opens it.

use olo_kit::commands::UiNode;

/// The part of a table's row that opens its task. The column list tells of a
/// row by the words of all its cells and by all of its width, so a cell says
/// with this where the title is. Agents don't read it.
pub const TITLE: &str = "Title";

/// How far beside a date or a circle a click is still on it.
const NEAR: f32 = 5.0;
/// The least of a row that is worth a click.
const LEAST: f32 = 8.0;

pub fn rows(nodes: &mut Vec<UiNode>) {
    table(nodes);
    for i in 0..nodes.len() {
        clear(nodes, i);
    }
}

/// A table's rows come after what is on them. Each goes before that, by its
/// task's name alone.
fn table(nodes: &mut Vec<UiNode>) {
    let mut i = 0;
    while i < nodes.len() {
        if nodes[i].role != "Row" {
            i += 1;
            continue;
        }
        let row = &nodes[i];
        let (top, foot, left) = (row.y, row.y + row.height, row.x);
        let on_it = |n: &UiNode| {
            let middle = n.y + n.height / 2.0;
            (top..foot).contains(&middle) && (matches!(n.role.as_str(), TITLE | "Cell") || n.x >= left && matches!(n.role.as_str(), "CheckBox" | "ToggleButton"))
        };
        let from = nodes[..i].iter().rposition(|n| !on_it(n)).map_or(0, |k| k + 1);
        nodes[from..=i].rotate_right(1);
        if let Some(k) = nodes[from..=i].iter().position(|n| n.role == TITLE) {
            let title = nodes.remove(from + k);
            i -= 1;
            let row = &mut nodes[from];
            let name = title.name.unwrap_or_default();
            let rest = row.name.take().unwrap_or_default().replacen(&name, "", 1);
            let rest: Vec<&str> = rest.split("  ").map(str::trim).filter(|s| !s.is_empty()).collect();
            row.value = (!rest.is_empty()).then(|| rest.join(", "));
            row.name = Some(name).filter(|n| !n.is_empty());
            // (A table that is scrolled sideways may not show the title.)
            if !title.offscreen && title.width >= LEAST {
                (row.x, row.width) = (title.x, title.width);
            }
        }
        // (Olo's outline leaves out the cells that come right after a row.)
        nodes[from + 1..=i].sort_by_key(|n| n.role != "Cell");
        i += 1;
    }
}

#[derive(Clone, Copy)]
struct Area {
    left: f32,
    top: f32,
    right: f32,
    foot: f32,
}

impl Area {
    fn of(n: &UiNode, more: f32) -> Area {
        Area { left: n.x - more, top: n.y - more, right: n.x + n.width + more, foot: n.y + n.height + more }
    }

    fn size(self) -> f32 {
        (self.right - self.left) * (self.foot - self.top)
    }

    fn middle(self) -> (f32, f32) {
        ((self.left + self.right) / 2.0, (self.top + self.foot) / 2.0)
    }

    fn holds(self, (x, y): (f32, f32)) -> bool {
        (self.left..=self.right).contains(&x) && (self.top..=self.foot).contains(&y)
    }
}

/// Where the middle of a row or a card is on something with a click of its
/// own, the row is told of without its foot, which leaves the title. (A narrow
/// block in the calendar has its circle there, and is told of without its top.)
fn clear(nodes: &mut [UiNode], i: usize) {
    let row = &nodes[i];
    if !row.clickable || row.offscreen || !matches!(row.role.as_str(), "ListItem" | "Row") {
        return;
    }
    let all = Area::of(row, 0.0);
    let smaller = |n: &UiNode| n.clickable && !n.offscreen && Area::of(n, 0.0).size() < all.size() && all.holds(Area::of(n, 0.0).middle());
    let on: Vec<Area> = nodes.iter().filter(|n| smaller(n)).map(|n| Area::of(n, NEAR)).collect();
    let free = |a: Area| !on.iter().any(|o| o.holds(a.middle()));
    if free(all) {
        return;
    }
    let cuts: [fn(&mut Area); 4] = [|a| a.foot -= 1.0, |a| a.top += 1.0, |a| a.left += 1.0, |a| a.right -= 1.0];
    let part = cuts.iter().find_map(|cut| {
        let mut a = all;
        while a.right - a.left >= LEAST && a.foot - a.top >= LEAST {
            if free(a) {
                return Some(a);
            }
            cut(&mut a);
        }
        None
    });
    if let Some(a) = part {
        let row = &mut nodes[i];
        (row.x, row.y, row.width, row.height) = (a.left, a.top, a.right - a.left, a.foot - a.top);
    }
}
