//! What a window holds in memory: what Todoist said (`base`), the queue,
//! and the two together (`shown`). It is brought up to date from the
//! store, whichever program changed that.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use serde_json::Value;

use crate::{
    command::{Command, Queued, State, apply, leave, needs_me_in_it},
    model::{Filter, Folder, Id, Label, Limits, Member, Note, Notice, Person, Project, Reminder, Section, Spot, Task, User, ViewOption, Workspace, World, id_of, text, yes},
    store::{News, Row, Standing, Store, Trouble},
};

/// Something Todoist no longer knows and didn't say was deleted.
#[derive(Debug, Clone, PartialEq)]
pub struct Lost {
    pub kind: String,
    pub id: Id,
    pub name: String,
    pub description: String,
    /// The task it is with, for a comment or a reminder.
    of: Option<Id>,
}

/// A copy costs little: the objects are shared.
#[derive(Debug, Default, Clone)]
pub struct Book {
    pub base: World,
    pub shown: World,
    pub queue: Vec<Queued>,
    pub lost: Vec<Lost>,
    /// The real IDs of things made here.
    pub temp: HashMap<Id, Id>,
    pub meta: HashMap<String, String>,
    /// Projects and sections Todoist said are deleted: a task that is
    /// still in one went with it.
    deleted: HashSet<Id>,
    /// Who Todoist said isn't in a shared project any more, under
    /// "project:person". What the copy has of a project this person left
    /// stays in it, and isn't shown.
    parted: HashSet<Id>,
    /// Views that were changed while Read-Only is on. This program shows
    /// them. They are never queued, and go when it is turned off.
    looks: Vec<Command>,
    /// All that Todoist no longer knows; `lost` is what of it a person
    /// can do something with.
    missing: Vec<Lost>,
    change: i64,
}

impl Book {
    pub fn open(store: &Store) -> Result<Book, Trouble> {
        let mut b = Book::default();
        b.refresh(store)?;
        Ok(b)
    }

    /// Reads what changed since last time. True when anything did.
    pub fn refresh(&mut self, store: &Store) -> Result<bool, Trouble> {
        let news = store.news(self.change)?;
        Ok(self.take(news))
    }

    /// How far this has read: what [`Store::news`] is asked from.
    pub fn read_to(&self) -> i64 {
        self.change
    }

    pub fn take(&mut self, news: News) -> bool {
        if news.change == self.change {
            return false;
        }
        self.change = news.change;
        self.meta = news.meta;
        self.temp = news.temp;
        for r in news.rows {
            self.row(r);
        }
        for v in news.done {
            if let Some(t) = Task::read(&v) {
                self.base.done.insert(t.id.clone(), Arc::new(t));
            }
        }
        let gone = &self.deleted;
        self.base.tasks.retain(|_, t| !gone.contains(&t.project) && t.section.as_ref().is_none_or(|s| !gone.contains(s)));
        // (Todoist says that a task is deleted and nothing of its comments
        // and reminders. They went with it.)
        let there = |t: &Id| self.base.tasks.contains_key(t) || self.base.done.contains_key(t) || self.missing.iter().any(|l| l.kind == "items" && l.id == *t);
        self.lost = self.missing.iter().filter(|l| l.of.as_ref().is_none_or(there)).cloned().collect();
        self.queue = news.queue;
        if self.setting("read_only") != Some("1") {
            self.looks.clear();
        }
        self.lay();
        true
    }

    /// Shows places as `commands` say, here only. What isn't about how
    /// something is looked at is left out.
    pub fn look(&mut self, commands: &[Command]) {
        self.looks.extend(commands.iter().filter(|c| c.is_look()).cloned());
        self.lay();
    }

    /// The queue on top of what Todoist said.
    fn lay(&mut self) {
        self.shown = self.base.clone();
        let me = &self.base.user.id;
        for project in self.parted.iter().filter_map(|m| m.strip_suffix(&**me)?.strip_suffix(':')) {
            if needs_me_in_it(&self.shown, project) {
                leave(&mut self.shown, project);
            }
        }
        for q in self.queue.iter().filter(|q| q.shows()) {
            apply(&mut self.shown, &q.command, q.made);
        }
        for c in &self.looks {
            apply(&mut self.shown, c, 0);
        }
    }

    /// A change that was just written to the queue, shown at once: the
    /// store's own answer follows with the next [`Book::refresh`].
    pub fn put(&mut self, commands: &[Command], now: i64) {
        for c in commands {
            apply(&mut self.shown, c, now);
            self.queue.push(Queued { seq: i64::MAX, command: c.clone(), state: State::Waiting, refusal: None, made: now, sent: None });
        }
    }

    /// The ID a thing has now, for one that was made here and has since
    /// got its real one.
    pub fn now(&self, id: &str) -> Id {
        self.temp.get(id).cloned().unwrap_or_else(|| id.into())
    }

    fn row(&mut self, r: Row) {
        fn put<T>(map: &mut HashMap<Id, Arc<T>>, r: &Row, read: impl FnOnce(&Value) -> Option<T>) {
            match read(&r.json).filter(|_| matches!(r.standing, Standing::Known | Standing::Unconfirmed)) {
                Some(it) => _ = map.insert(r.id.clone(), Arc::new(it)),
                None => _ = map.remove(&r.id),
            }
        }
        self.missing.retain(|l| !(l.kind == r.kind && l.id == r.id));
        if r.standing == Standing::Missing {
            let name = ["content", "name"].iter().map(|k| text(&r.json, k)).find(|s| !s.is_empty()).unwrap_or("");
            self.missing.push(Lost { kind: r.kind.clone(), id: r.id.clone(), name: name.into(), description: text(&r.json, "description").into(), of: id_of(&r.json, "item_id") });
        }
        if matches!(r.kind.as_str(), "projects" | "sections") {
            if r.standing == Standing::Deleted {
                self.deleted.insert(r.id.clone());
            } else {
                self.deleted.remove(&r.id);
            }
        }
        if r.kind == "collaborator_states" {
            if r.standing == Standing::Deleted {
                self.parted.insert(r.id.clone());
            } else {
                self.parted.remove(&r.id);
            }
        }
        let w = &mut self.base;
        match r.kind.as_str() {
            "items" => {
                if r.standing == Standing::Known {
                    w.done.remove(&r.id);
                }
                if r.standing == Standing::Deleted {
                    // (Completed ones come back right after, from the
                    // table of those.)
                    w.done.remove(&r.id);
                }
                put(&mut w.tasks, &r, Task::read);
            }
            "projects" => put(&mut w.projects, &r, Project::read),
            "sections" => put(&mut w.sections, &r, Section::read),
            "labels" => put(&mut w.labels, &r, Label::read),
            "notes" | "project_notes" => put(&mut w.notes, &r, Note::read),
            "reminders" => put(&mut w.reminders, &r, Reminder::read),
            "view_options" => put(&mut w.views, &r, |v| Some(ViewOption::read(v))),
            "collaborators" => put(&mut w.people, &r, Person::read),
            "collaborator_states" => put(&mut w.members, &r, Member::read),
            "workspace_users" => put(&mut w.team, &r, |v| Some((id_of(v, "workspace_id")?, Person::read(v)?))),
            "workspaces" => put(&mut w.workspaces, &r, Workspace::read),
            "folders" => put(&mut w.folders, &r, Folder::read),
            "filters" | "workspace_filters" => put(&mut w.filters, &r, Filter::read),
            "live_notifications" => put(&mut w.notices, &r, Notice::read),
            "locations" => put(&mut w.spots, &r, |v| {
                let at = |n: usize| v.get(n).and_then(Value::as_str).map(str::to_owned);
                Some(Spot { name: at(0)?, lat: at(1)?, long: at(2)?, leaving: false, radius: 100 })
            }),
            "project_view_options_defaults" => put(&mut w.views, &r, |v| Some(ViewOption::read(v))),
            "user_item_orders" => {
                if let Some(item) = r.id.strip_prefix("day:") {
                    match r.json.get("order_key").and_then(Value::as_str).filter(|_| r.standing == Standing::Known) {
                        Some(k) => _ = w.day_keys.insert(item.into(), k.into()),
                        None => _ = w.day_keys.remove(item),
                    }
                }
            }
            "completed_info" => {
                if let Some(task) = id_of(&r.json, "item_id") {
                    w.done_under.insert(task, r.json.get("completed_items").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize);
                }
            }
            "user" => w.user = User::read(&r.json).unwrap_or_default(),
            "user_plan_limits" => w.limits = Limits::read(&r.json),
            "user_settings" => w.reset_subtasks = yes(&r.json, "reset_recurring_subtasks"),
            _ => {}
        }
    }

    /// Changes that haven't reached Todoist.
    pub fn unsent(&self) -> usize {
        self.queue.iter().filter(|q| q.unsent()).count()
    }

    pub fn refused(&self) -> impl Iterator<Item = &Queued> {
        self.queue.iter().filter(|q| q.state == State::Refused)
    }

    /// Changes the person has to decide about.
    pub fn undecided(&self) -> impl Iterator<Item = &Queued> {
        self.queue.iter().filter(|q| matches!(q.state, State::Refused | State::Asked))
    }

    pub fn setting(&self, key: &str) -> Option<&str> {
        self.meta.get(key).map(String::as_str)
    }

    /// The last sync that went well (seconds since 1970).
    pub fn synced(&self) -> Option<i64> {
        self.setting("synced").and_then(|s| s.parse().ok())
    }
}
