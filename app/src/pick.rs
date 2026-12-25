//! The lists to pick from: labels for some tasks, where they move to,
//! where a section moves to, and Go To….

use tickbox_core::{
    Id, World,
    edit::{self, To},
    model::Project,
    places::Place,
};

use crate::{
    acts::Act,
    panel::{self, About, Item, List, NEW, Pick, Sign},
    say,
    win::{After, Main, Msg, place_name, place_word},
    words::w,
};

/// Every project with its sections, in the sidebar's order. `may` leaves
/// out what can't be changed.
pub fn places(world: &World, sections: bool, may: &dyn Fn(&str) -> bool) -> Vec<Item> {
    let mut out = Vec::new();
    let add = |p: &Project, depth: usize, more: &str, out: &mut Vec<Item>| {
        if !may(&p.id) {
            return;
        }
        let name = if p.inbox { w("Inbox").to_string() } else { p.name.clone() };
        out.push(Item { depth, more: more.to_owned(), ..Item::new(format!("project:{}", p.id), name.clone(), Sign::of(p)) });
        if sections {
            for s in world.sections_of(&p.id) {
                out.push(Item { depth: depth + 1, more: name.clone(), ..Item::new(format!("section:{}", s.id), s.name.clone(), Sign::None) });
            }
        }
    };
    let inbox = world.inbox().and_then(|i| world.projects.get(i)).cloned();
    for (p, depth) in inbox.into_iter().map(|p| (p, 0)).chain(world.project_tree()) {
        add(&p, depth, "", &mut out);
    }
    for s in world.workspaces_in_order() {
        let at = out.len();
        for p in world.projects_in(&s.id, None) {
            add(&p, 0, &s.name, &mut out);
        }
        for f in world.folders_in(&s.id) {
            for p in world.projects_in(&s.id, Some(&f.id)) {
                add(&p, 0, &f.name, &mut out);
            }
        }
        if out.len() > at {
            out.insert(at, Item { heading: true, ..Item::new(String::new(), s.name.clone(), Sign::None) });
        }
    }
    out
}

pub fn target(key: &str) -> Option<To> {
    let (kind, id) = key.split_once(':')?;
    Some(if kind == "section" { To::Section(id.into()) } else { To::Project(id.into()) })
}

pub fn all_places() -> List {
    List { name: w("Move To"), items: Vec::new(), empty: w("No project or section has that name."), several: false, new: None }
}

pub fn move_to(v: &mut Main, ids: Vec<Id>, cx: &mut olo_kit::Cx<Main>) {
    let items = places(v.shown(), true, &|p| v.may_change(p));
    let to = cx.messenger();
    let at = v.place_for_panel(&ids, About::Project);
    panel::pick(&mut v.picker, w("Move To"), 300.0, List { items, ..all_places() }, at, cx, move |key, _| {
        if let Some(t) = target(key) {
            to.send(Msg::Act(ids.clone(), Act::Move(t)));
        }
    });
}

pub fn move_section(v: &mut Main, id: &Id, cx: &mut olo_kit::Cx<Main>) {
    let Some(s) = v.shown().sections.get(id).cloned() else { return };
    let mut items = places(v.shown(), false, &|p| v.may_change(p));
    items.retain(|i| i.key != format!("project:{}", s.project));
    let to = cx.messenger();
    panel::open(&mut v.picker, w("Move Section To"), 300.0, move |cx| {
        Pick::new(cx, List { items, ..all_places() }, move |key, _| {
            if let Some(To::Project(p)) = target(key) {
                to.send(Msg::Change(edit::move_section(&s, &p), After::Step));
            }
        })
    });
}

/// The account's labels, those that are on every one of the tasks
/// checked.
pub fn label_items(world: &World, on: &dyn Fn(&str) -> bool) -> Vec<Item> {
    world.labels_in_order().iter().map(|l| Item { on: Some(on(&l.name)), ..Item::new(l.name.clone(), l.name.clone(), Sign::Label(l.color.clone())) }).collect()
}

pub fn label_list(items: Vec<Item>) -> List {
    List { name: w("Labels"), items, empty: w("Type a name to make a label."), several: true, new: Some("New Label “{}”") }
}

pub fn labels(v: &mut Main, ids: Vec<Id>, cx: &mut olo_kit::Cx<Main>) {
    let tasks: Vec<_> = ids.iter().filter_map(|i| v.shown().tasks.get(i)).cloned().collect();
    let mut items = label_items(v.shown(), &|l| tasks.iter().all(|t| t.labels.iter().any(|x| x == l)));
    // (A label someone else gave it, that isn't one of this account's.)
    for l in tasks.iter().flat_map(|t| &t.labels) {
        if !items.iter().any(|i| i.key == *l) {
            items.push(Item { on: Some(tasks.iter().all(|t| t.labels.contains(l))), ..Item::new(l.clone(), l.clone(), Sign::Label("charcoal".into())) });
        }
    }
    let to = cx.messenger();
    let title = if ids.len() == 1 { w("Labels").to_string() } else { say!("Labels of {} Tasks", ids.len()) };
    let at = v.place_for_panel(&ids, About::Labels);
    panel::pick(&mut v.picker, title, 280.0, label_list(items), at, cx, move |key, on| {
        to.send(Msg::Act(ids.clone(), Act::Label(key.strip_prefix(NEW).unwrap_or(key).to_owned(), on)));
    });
}

/// Every place by its name.
pub fn go_to(v: &mut Main, cx: &mut olo_kit::Cx<Main>) {
    let mut fixed = vec![Place::Inbox, Place::Today, Place::Upcoming, Place::Labels, Place::Completed, Place::Activity, Place::Archived];
    if v.shown().shares() {
        fixed.extend([Place::Mine, Place::Notices]);
    }
    let fixed = fixed.into_iter().map(|p| (p.clone(), crate::view::place_sign(&p)));
    let mut items: Vec<Item> = fixed.map(|(p, sign)| Item::new(format!("place:{}", place_word(&p)), place_name(v, &p).to_string(), sign)).collect();
    items.extend(places(v.shown(), true, &|_| true).into_iter().filter(|i| i.sign != Sign::Icon("folder")));
    let world = v.shown();
    let teams = world.workspaces_in_order();
    for f in std::iter::once(None).chain(teams.iter().map(|t| Some(&*t.id))).flat_map(|t| world.filters_in_order(t)) {
        items.push(Item { more: w("Filter").to_string(), ..Item::new(format!("place:{}", place_word(&Place::Filter(f.id.clone()))), f.name.clone(), Sign::Funnel(f.color.clone())) });
    }
    items.extend(
        v.shown()
            .labels_in_order()
            .iter()
            .map(|l| Item { more: w("Label").to_string(), ..Item::new(format!("place:{}", place_word(&Place::Label(l.name.clone()))), l.name.clone(), Sign::Label(l.color.clone())) }),
    );
    items.extend(v.shown().shared_labels().into_iter().map(|l| Item { more: w("Label").to_string(), ..Item::new(format!("place:label:{l}"), l, Sign::Label("charcoal".into())) }));
    let to = cx.messenger();
    panel::open(&mut v.picker, w("Go To"), 320.0, move |cx| {
        Pick::new(cx, List { name: w("Go To"), items, empty: w("Nothing has that name."), several: false, new: None }, move |key, _| {
            let command = match key.split_once(':') {
                Some(("section", id)) => format!("section-show:{id}"),
                Some(("project", id)) => format!("place:project:{id}"),
                _ => key.to_owned(),
            };
            to.send(Msg::Command(command));
        })
    });
}

/// The people a task in this project can be given to, and nobody.
pub fn people(world: &World, project: &str, on: Option<&Id>) -> Vec<Item> {
    let nobody = Item { on: Some(on.is_none()), ..Item::new("", w("Nobody"), Sign::None) };
    let me = &world.user.id;
    std::iter::once(nobody)
        .chain(world.assignable(project).into_iter().map(|p| {
            let more = if p.id == *me { w("You").to_string() } else { String::new() };
            Item { more, on: Some(on == Some(&p.id)), ..Item::new(p.id.to_string(), p.name.clone(), Sign::Person(p.name)) }
        }))
        .collect()
}

pub fn people_list(items: Vec<Item>) -> List {
    List { name: w("Assign To"), items, empty: w("Nobody in the project has that name."), several: false, new: None }
}

/// Whose the tasks are: those of one project, whose people are offered.
pub fn assign(v: &mut Main, ids: Vec<Id>, cx: &mut olo_kit::Cx<Main>) {
    let tasks: Vec<_> = ids.iter().filter_map(|i| v.shown().tasks.get(i)).cloned().collect();
    let Some(project) = tasks.first().map(|t| t.project.clone()).filter(|p| tasks.iter().all(|t| t.project == *p)) else { return };
    let one = tasks[0].responsible.as_ref().filter(|r| tasks.iter().all(|t| t.responsible.as_ref() == Some(r)));
    let mut items = people(v.shown(), &project, one);
    if one.is_none() && tasks.iter().any(|t| t.responsible.is_some()) {
        items[0].on = Some(false);
    }
    let to = cx.messenger();
    let at = v.place_for_panel(&ids, About::Person);
    panel::pick(&mut v.picker, w("Assign To"), 280.0, people_list(items), at, cx, move |key, _| {
        to.send(Msg::Act(ids.clone(), Act::Assign((!key.is_empty()).then(|| key.into()))));
    });
}
