//! The stand-in's second half: filters, teams, sharing, notifications and
//! what Todoist answers outside `/sync`.

use super::*;
use crate::model::ViewOption;

/// How long an e-mail address, a CSV line or a list here is never matters:
/// the answers have Todoist's form, and as much in them as a window shows.
const EVENTS: usize = 400;

impl State {
    fn me(&self) -> String {
        self.singles.get("user").map(|u| text(&u.0, "id").to_owned()).unwrap_or_default()
    }

    /// Writes down that something happened, for the activity log.
    pub fn log(&mut self, thing: &str, id: &str, what: &str, who: &str, extra: Value) {
        let v = match thing {
            "note" => self.get("notes", id).or_else(|| self.get("project_notes", id)),
            t => self.get(&format!("{t}s"), id),
        };
        let v = v.cloned().unwrap_or_default();
        let task = if thing == "note" { v["item_id"].clone() } else { v["parent_id"].clone() };
        let project = match thing {
            "project" => json!(id),
            "note" if v["project_id"].is_null() => self.get("items", v["item_id"].as_str().unwrap_or("")).map(|t| t["project_id"].clone()).unwrap_or(Value::Null),
            _ => v["project_id"].clone(),
        };
        let mut x = json!({ "client": "Tickbox" });
        x[if matches!(thing, "item" | "note") { "content" } else { "name" }] = if matches!(thing, "item" | "note") { v["content"].clone() } else { v["name"].clone() };
        for (k, new) in extra.as_object().into_iter().flatten() {
            x[k] = new.clone();
        }
        let at = self.stamp();
        self.events.push(json!({
            "id": self.events.len() + 1, "object_type": thing, "object_id": id, "event_type": what, "event_date": at, "parent_project_id": project,
            "parent_item_id": if thing == "project" { Value::Null } else { task }, "initiator_id": who, "extra_data": x
        }));
        if self.events.len() > EVENTS {
            self.events.remove(0);
        }
    }

    /// What a command that went well leaves in the log.
    pub fn logged(&mut self, kind: &str, args: &Value, made: Option<&str>, before: Option<&Value>) {
        let me = self.me();
        let id = made.unwrap_or(text(args, "id")).to_owned();
        let (thing, what) = match kind {
            "item_add" => ("item", "added"),
            "item_complete" | "item_close" => ("item", "completed"),
            "item_uncomplete" => ("item", "uncompleted"),
            "item_delete" => ("item", "deleted"),
            "note_add" => ("note", "added"),
            "note_update" => ("note", "updated"),
            "note_delete" => ("note", "deleted"),
            "project_add" => ("project", "added"),
            "project_archive" => ("project", "archived"),
            "project_unarchive" => ("project", "unarchived"),
            "project_delete" => ("project", "deleted"),
            "section_add" => ("section", "added"),
            "item_update" | "project_update" => {
                let Some(b) = before else { return };
                let mut x = json!({});
                for (k, last) in [("content", "last_content"), ("description", "last_description"), ("name", "last_name"), ("responsible_uid", "last_responsible_uid")] {
                    if let Some(new) = args.get(k).filter(|new| **new != b[k]) {
                        (x[k], x[last]) = (new.clone(), b[k].clone());
                    }
                }
                if args.get("due").is_some() {
                    let new = self.get("items", &id).map(|t| t["due"]["date"].clone()).unwrap_or(Value::Null);
                    if new != b["due"]["date"] {
                        (x["due_date"], x["last_due_date"]) = (new, b["due"]["date"].clone());
                    }
                }
                if x.as_object().is_none_or(|x| x.is_empty()) {
                    return;
                }
                return self.log(if kind == "item_update" { "item" } else { "project" }, &id, "updated", &me, x);
            }
            _ => return,
        };
        self.log(thing, &id, what, &me, Value::Null);
    }

    pub fn notice(&mut self, kind: &str, from: &str, more: Value) {
        let id = self.new_id();
        let at = self.stamp();
        let mut v = json!({ "id": id, "notification_type": kind, "notification_key": format!("standin_{id}"), "created_at": at, "is_unread": true, "from_uid": from, "seq_no": self.change });
        for (k, new) in more.as_object().into_iter().flatten() {
            v[k] = new.clone();
        }
        self.put("live_notifications", &id, v);
    }

    fn may_manage(&self, project: &str) -> Result<(), Value> {
        let p = self.get("projects", project).filter(|p| !yes(p, "is_deleted")).ok_or_else(|| refusal("PROJECT_NOT_FOUND", 23, 404, "Project not found"))?;
        match text(p, "role") {
            "" | "CREATOR" | "ADMIN" => Ok(()),
            _ => Err(refusal("FORBIDDEN", 32, 403, "Forbidden")),
        }
    }

    /// The commands beyond tasks, projects, sections, labels, comments and
    /// reminders. None for one it doesn't know.
    pub fn run_more(&mut self, kind: &str, args: &Value) -> Option<Result<Option<String>, Value>> {
        let id = text(args, "id").to_owned();
        let given = |k: &str| args.get(k).cloned();
        let me = self.me();
        let strings = |k: &str| args[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>();
        let done: Result<(), Value> = match kind {
            "filter_add" | "workspace_filter_add" => {
                let of = if kind == "filter_add" { "filters" } else { "workspace_filters" };
                let most = self.singles.get("user_plan_limits").and_then(|l| number(&l.0["current"], "max_filters")).unwrap_or(150);
                if of == "filters" && self.which("filters", |_| true).len() as i64 >= most {
                    return Some(Err(refusal("MAX_FILTERS_REACHED", 50, 403, "Maximum number of filters reached")));
                }
                if text(args, "query").is_empty() || text(args, "query").chars().count() > 1024 {
                    return Some(Err(refusal("INVALID_SEARCH_QUERY", 90, 400, "The search query is incorrect")));
                }
                let new = self.new_id();
                let key = given("order_key").unwrap_or_else(|| json!(self.last_key(of, |_| true)));
                let mut v = json!({ "id": new, "name": text(args, "name"), "query": text(args, "query"), "description": text(args, "description"), "color": given("color").unwrap_or(json!("charcoal")), "item_order": 1, "order_key": key, "is_favorite": yes(args, "is_favorite"), "is_deleted": false, "is_frozen": false });
                if of == "workspace_filters" {
                    v["workspace_id"] = given("workspace_id").unwrap_or(Value::Null);
                    v["creator_uid"] = json!(me);
                }
                self.put(of, &new, v);
                return Some(Ok(Some(new)));
            }
            "filter_update" => return Some(self.set("filters", args, &["name", "query", "description", "color", "order_key", "is_favorite"])),
            "workspace_filter_update" => return Some(self.set("workspace_filters", args, &["name", "query", "description", "color", "order_key", "is_favorite"])),
            "filter_update_orders" | "workspace_filter_update_orders" => {
                let of = if kind == "filter_update_orders" { "filters" } else { "workspace_filters" };
                args["id_order_mapping"].as_object().cloned().unwrap_or_default().into_iter().try_for_each(|(id, n)| self.change(of, &id, |f| f["item_order"] = n))
            }
            "filter_delete" => self.delete("filters", &id),
            "workspace_filter_delete" => self.delete("workspace_filters", &id),
            "label_rename" | "label_delete_occurrences" => {
                let old = json!(text(args, if kind == "label_rename" { "name_old" } else { "name" }));
                self.which("items", |t| t["labels"].as_array().is_some_and(|l| l.contains(&old))).iter().try_for_each(|t| {
                    self.change("items", t, |t| {
                        let l = t["labels"].as_array_mut().unwrap();
                        l.retain(|x| *x != old);
                        if kind == "label_rename" && !l.contains(&args["name_new"]) {
                            l.push(args["name_new"].clone());
                        }
                    })
                })
            }
            "folder_add" => {
                let new = self.new_id();
                let key = self.last_key("folders", |_| true);
                self.put(
                    "folders",
                    &new,
                    json!({ "id": new, "name": text(args, "name"), "workspace_id": given("workspace_id"), "is_deleted": false, "default_order": 1, "default_order_key": key, "child_order": 1 }),
                );
                for p in strings("add_project_ids") {
                    _ = self.change("projects", &p, |p| p["folder_id"] = json!(new));
                }
                return Some(Ok(Some(new)));
            }
            "folder_update" => {
                let r = self.set("folders", args, &["name", "default_order_key"]);
                for p in strings("add_project_ids") {
                    _ = self.change("projects", &p, |p| p["folder_id"] = json!(id));
                }
                for p in strings("remove_project_ids") {
                    _ = self.change("projects", &p, |p| p["folder_id"] = Value::Null);
                }
                return Some(r);
            }
            "folder_delete" => {
                for p in self.which("projects", |p| text(p, "folder_id") == id) {
                    _ = self.change("projects", &p, |p| p["folder_id"] = Value::Null);
                }
                self.delete("folders", &id)
            }
            "workspace_update" => return Some(self.set("workspaces", args, &["name", "description", "is_collapsed"])),
            "project_move_to_workspace" | "project_move_to_personal" => {
                let p = text(args, "project_id").to_owned();
                let (w, f) = (given("workspace_id").unwrap_or(Value::Null), given("folder_id").unwrap_or(Value::Null));
                self.projects_under(&p).iter().try_for_each(|p| self.change("projects", p, |p| (p["workspace_id"], p["folder_id"], p["parent_id"]) = (w.clone(), f.clone(), Value::Null)))
            }
            "share_project" => {
                let p = text(args, "project_id").to_owned();
                if let Err(e) = self.may_manage(&p) {
                    return Some(Err(e));
                }
                let email = text(args, "email").to_owned();
                if !email.contains('@') {
                    return Some(Err(refusal("INVALID_EMAIL", 36, 400, "Email is invalid")));
                }
                let known = self.which("collaborators", |c| text(c, "email") == email).pop();
                let who = known.unwrap_or_else(|| {
                    let id = format!("47{:02}", 20 + self.which("collaborators", |_| true).len());
                    self.put("collaborators", &id, json!({ "id": id, "email": email, "full_name": email, "timezone": "Europe/Amsterdam", "image_id": null }));
                    id
                });
                self.member(&p, &me, "active", if text(self.get("projects", &p).unwrap(), "workspace_id").is_empty() { None } else { Some("CREATOR") });
                self.member(&p, &who, "invited", args.get("role").and_then(Value::as_str));
                self.log("project", &p, "shared", &me, Value::Null);
                self.change("projects", &p, |p| (p["is_shared"], p["can_assign_tasks"]) = (json!(true), json!(true)))
            }
            "delete_collaborator" => {
                let p = text(args, "project_id").to_owned();
                let mine = self.singles.get("user").is_some_and(|u| text(&u.0, "email") == text(args, "email"));
                let who = if mine { me.to_string() } else { self.which("collaborators", |c| text(c, "email") == text(args, "email")).pop().unwrap_or_default() };
                for t in self.which("items", |t| text(t, "project_id") == p && text(t, "responsible_uid") == who) {
                    _ = self.change("items", &t, |t| t["responsible_uid"] = Value::Null);
                }
                self.change("collaborator_states", &format!("{p}:{who}"), |s| s["is_deleted"] = json!(true))
            }
            "project_change_role" => match self.may_manage(&id) {
                Err(e) => Err(e),
                Ok(()) => self.change("collaborator_states", &format!("{id}:{}", text(args, "user_id")), |s| s["role"] = args["role"].clone()),
            },
            "project_leave" => {
                let p = text(args, "project_id").to_owned();
                _ = self.change("collaborator_states", &format!("{p}:{me}"), |s| s["is_deleted"] = json!(true));
                self.log("project", &p, "left", &me, Value::Null);
                self.delete("projects", &p)
            }
            "accept_invitation" | "reject_invitation" | "biz_accept_invitation" | "biz_reject_invitation" => {
                let asked = text(args, "invitation_id").to_owned();
                let Some(n) = self.which("live_notifications", |n| text(n, "invitation_id") == asked && text(n, "state") == "invited").pop() else {
                    return Some(Err(refusal("NOT_FOUND", 478, 404, "Invitation not found")));
                };
                let v = self.get("live_notifications", &n).cloned().unwrap();
                if text(&v, "invitation_secret") != text(args, "invitation_secret") {
                    return Some(Err(refusal("FORBIDDEN", 32, 403, "Forbidden")));
                }
                let yes = kind.contains("accept");
                if yes && !kind.starts_with("biz") {
                    let p = self.new_id();
                    let (at, key) = (self.stamp(), self.last_key("projects", |p| p["parent_id"].is_null()));
                    let mut new = accounts::project(&p, text(&v, "from_uid"), text(&v, "project_name"), "violet", Value::Null, json!(key), &at);
                    (new["is_shared"], new["can_assign_tasks"]) = (json!(true), json!(true));
                    self.put("projects", &p, new);
                    self.member(&p, &me, "active", None);
                    self.member(&p, text(&v, "from_uid"), "active", None);
                }
                self.change("live_notifications", &n, |n| n["state"] = json!(if yes { "accepted" } else { "rejected" }))
            }
            "live_notifications_mark_read" | "live_notifications_mark_unread" => {
                strings("ids").iter().try_for_each(|n| self.change("live_notifications", n, |n| n["is_unread"] = json!(kind.ends_with("unread"))))
            }
            "live_notifications_mark_read_all" => {
                self.which("live_notifications", |n| yes(n, "is_unread")).iter().try_for_each(|n| self.change("live_notifications", n, |n| n["is_unread"] = json!(false)))
            }
            "note_reaction_add" | "note_reaction_remove" => {
                let of = if self.get("notes", &id).is_some() { "notes" } else { "project_notes" };
                let sign = text(args, "reaction").to_owned();
                self.change(of, &id, |n| {
                    if !n["reactions"].is_object() {
                        n["reactions"] = json!({});
                    }
                    let who = &mut n["reactions"][&sign];
                    let mut all: Vec<Value> = who.as_array().cloned().unwrap_or_default();
                    all.retain(|w| *w != json!(me));
                    if kind == "note_reaction_add" {
                        all.push(json!(me));
                    }
                    *who = json!(all);
                    if all.is_empty() {
                        n["reactions"].as_object_mut().unwrap().remove(&sign);
                    }
                })
            }
            "view_options_delete" => {
                if let Err(e) = super::capitals(args) {
                    return Some(Err(e));
                }
                let name = ViewOption::name(text(args, "view_type"), args.get("object_id").and_then(Value::as_str));
                self.change("view_options", &name, |v| v["is_deleted"] = json!(true))
            }
            "project_view_options_defaults_set" => {
                let p = text(args, "project_id").to_owned();
                if let Err(e) = self.may_manage(&p).and_then(|()| super::capitals(args)) {
                    return Some(Err(e));
                }
                let mut v = self.get("project_view_options_defaults", &p).filter(|v| !yes(v, "is_deleted")).cloned().unwrap_or_else(|| json!({ "is_deleted": false }));
                for (k, new) in args.as_object().into_iter().flatten() {
                    if k == "property_settings" { super::patch(&mut v[k], new) } else { v[k] = new.clone() }
                }
                self.put("project_view_options_defaults", &p, v);
                Ok(())
            }
            "update_goals" => {
                for (k, v) in args.as_object().into_iter().flatten() {
                    self.goals.insert(k.clone(), v.clone());
                }
                Ok(())
            }
            "clear_locations" => {
                for l in self.which("locations", |_| true) {
                    self.objects.remove(&("locations".into(), l));
                }
                Ok(())
            }
            _ => return None,
        };
        Some(done.map(|()| None))
    }

    fn member(&mut self, project: &str, person: &str, state: &str, role: Option<&str>) {
        let id = format!("{project}:{person}");
        if self.get("collaborator_states", &id).is_none_or(|s| yes(s, "is_deleted")) {
            self.put("collaborator_states", &id, json!({ "project_id": project, "user_id": person, "state": state, "is_deleted": false, "role": role }));
        }
    }

    /// The addresses outside `/sync`. None for one it doesn't know.
    pub fn answer_more(&mut self, method: &str, path: &str, form: &HashMap<String, String>, body: &[u8], port: u16) -> Option<(u16, Value)> {
        let asked = |k: &str| form.get(k).map(String::as_str).filter(|v| !v.is_empty());
        let sent: Value = serde_json::from_slice(body).unwrap_or_default();
        let page = |all: Vec<Value>, name: &str| {
            let limit = asked("limit").and_then(|l| l.parse().ok()).unwrap_or(50usize);
            let from = asked("cursor").and_then(|c| c.parse().ok()).unwrap_or(0usize);
            let more = all.len() > from + limit;
            let mut v = json!({ "next_cursor": if more { json!((from + limit).to_string()) } else { Value::Null } });
            v[name] = all.into_iter().skip(from).take(limit).collect();
            Some((200, v))
        };
        let not_found = Some((404, refusal("NOT_FOUND", 478, 404, "Not found")));
        match (method, path) {
            ("GET", "activities") => {
                let mut all: Vec<Value> = self.events.iter().rev().cloned().collect();
                if let (Some(id), Some("true")) = (asked("object_id"), asked("include_child_objects")) {
                    all.retain(|e| text(e, "object_id") == id || (text(e, "object_type") == "note" && text(e, "parent_item_id") == id));
                } else {
                    all.retain(|e| asked("object_type").is_none_or(|t| text(e, "object_type") == t) && asked("object_id").is_none_or(|t| text(e, "object_id") == t));
                }
                for (k, field) in [("parent_project_id", "parent_project_id"), ("initiator_id", "initiator_id"), ("event_type", "event_type")] {
                    if let Some(v) = asked(k) {
                        all.retain(|e| text(e, field) == v);
                    }
                }
                let days = self.singles.get("user_plan_limits").and_then(|l| number(&l.0["current"], "activity_log_limit")).unwrap_or(-1);
                if days >= 0 {
                    let first = plus(self.now().date(), -(days as i32)).to_string();
                    all.retain(|e| text(e, "event_date") >= first.as_str());
                }
                all.sort_by(|a, b| text(b, "event_date").cmp(text(a, "event_date")));
                page(all, "results")
            }
            ("GET", "user") => Some((200, self.singles.get("user").map(|u| u.0.clone()).unwrap_or_default())),
            ("GET", "tasks/completed/stats") => Some((200, self.stats())),
            ("GET", "templates") => {
                let own = asked("template_source") != Some("todoist");
                let team = asked("template_source") == Some("workspace");
                let words = asked("query").unwrap_or("").to_lowercase();
                let all = self.templates.iter().filter(|t| yes(t, "own") == own && yes(t, "team") == team && text(t, "name").to_lowercase().contains(&words)).map(|t| {
                    json!({ "id": t["id"], "name": t["name"], "template_type": "project", "short_description": t["about"], "long_description": t["about"], "creator": { "name": if own { "Sam Example" } else { "Doist" } }, "workspace_id": if team { json!("90001") } else { Value::Null }, "can_edit": own, "category_ids": [], "more_resources": [] })
                });
                page(all.collect(), "results")
            }
            ("POST", "templates/user") => {
                let Some(project) = self.get("projects", text(&sent, "project_id")).cloned() else { return not_found };
                let id = self.new_id();
                let of = text(&project, "id").to_owned();
                let take = |s: &State, kind: &str| s.which(kind, |v| text(v, "project_id") == of && !yes(v, "checked")).iter().filter_map(|i| s.get(kind, i).cloned()).collect::<Vec<_>>();
                let v = json!({ "id": id, "name": sent["name"], "about": sent["description"], "own": true, "team": yes(&sent, "for_workspace"), "sections": take(self, "sections"), "items": take(self, "items") });
                self.templates.push(v);
                Some((200, json!({ "id": id, "name": sent["name"] })))
            }
            ("POST", "templates/import_into_project_from_template_id") => {
                let Some(t) = self.templates.iter().find(|t| t["id"] == sent["template_id"]).cloned() else { return not_found };
                self.pour(&t, text(&sent, "project_id"));
                Some((200, json!({ "status": "ok", "template_type": "project", "projects": [] })))
            }
            ("POST", "templates/create_project_from_file" | "templates/import_into_project_from_file") => {
                let said = String::from_utf8_lossy(body).into_owned();
                let field = |name: &str| said.split_once(&format!("name=\"{name}\"\r\n\r\n")).and_then(|(_, r)| r.split_once("\r\n")).map(|(v, _)| v.to_owned());
                let file = said.split_once("name=\"file\"").and_then(|(_, r)| r.split_once("\r\n\r\n")).and_then(|(_, r)| r.rsplit_once("\r\n--")).map(|(f, _)| f.to_owned()).unwrap_or_default();
                let mut lines = file.lines();
                if !lines.next().is_some_and(|l| l.to_uppercase().starts_with("TYPE,CONTENT")) {
                    return Some((400, refusal("INVALID_CSV", 20, 400, "The file isn't a template")));
                }
                let project = match field("project_id") {
                    Some(p) => p,
                    None => self.run("project_add", &json!({ "name": field("name") })).ok().flatten().unwrap_or_default(),
                };
                let mut section = Value::Null;
                for l in lines {
                    let mut parts = l.splitn(3, ',');
                    match (parts.next().unwrap_or(""), parts.next().unwrap_or("").trim_matches('"')) {
                        ("section", name) => section = self.run("section_add", &json!({ "project_id": project, "name": name })).ok().flatten().map_or(Value::Null, |s| json!(s)),
                        ("task", name) => _ = self.run("item_add", &json!({ "project_id": project, "section_id": section, "content": name })),
                        _ => {}
                    }
                }
                Some((200, json!({ "status": "ok", "project_id": project, "template_type": "project", "projects": [] })))
            }
            ("GET", "templates/file") => {
                let of = asked("project_id")?.to_owned();
                let mut out = "TYPE,CONTENT,DESCRIPTION,PRIORITY,INDENT,AUTHOR,RESPONSIBLE,DATE,DATE_LANG,TIMEZONE\n".to_owned();
                let mut lines = |s: &State, section: Option<&str>| {
                    for t in s.which("items", |t| text(t, "project_id") == of && !yes(t, "checked") && t["section_id"].as_str() == section) {
                        let t = s.get("items", &t).unwrap();
                        out.push_str(&format!(
                            "task,\"{}\",\"{}\",{},1,,,{},en,\n",
                            text(t, "content").replace('"', "\"\""),
                            text(t, "description").replace('"', "\"\""),
                            5 - number(t, "priority").unwrap_or(1),
                            text(&t["due"], "string")
                        ));
                    }
                };
                lines(self, None);
                let sections = self.which("sections", |s| text(s, "project_id") == of);
                for s in sections {
                    let mut part = format!("section,\"{}\",,,,,,,,\n", text(self.get("sections", &s).unwrap(), "name"));
                    for t in self.which("items", |t| text(t, "section_id") == s && !yes(t, "checked")) {
                        part.push_str(&format!("task,\"{}\",,{},1,,,,en,\n", text(self.get("items", &t).unwrap(), "content"), 4));
                    }
                    out.push_str(&part);
                }
                Some((200, json!(out)))
            }
            ("PUT", "emails") => {
                let key = format!("{}:{}", text(&sent, "obj_type"), text(&sent, "obj_id"));
                let n = self.emails.len() + 1;
                let e = self.emails.entry(key).or_insert_with(|| format!("add.task.{n}.standin@todoist.example")).clone();
                Some((200, json!({ "email": e })))
            }
            ("DELETE", "emails") => {
                self.emails.remove(&format!("{}:{}", asked("obj_type")?, asked("obj_id")?));
                Some((200, json!({ "status": "ok" })))
            }
            ("GET", "backups") => {
                let today = self.now().date();
                let all: Vec<Value> = (0..3).map(|n| plus(today, -n)).map(|d| json!({ "version": format!("{d} 02:06"), "url": format!("http://127.0.0.1:{port}/files/backup-{d}") })).collect();
                for b in &all {
                    let name = text(b, "url").rsplit('/').next().unwrap_or("").to_owned();
                    self.files.insert(name, ("application/zip".into(), b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0".to_vec()));
                }
                Some((200, json!(all)))
            }
            ("GET", "workspaces/users") => {
                let all = self.which("workspace_users", |_| true).iter().filter_map(|i| self.get("workspace_users", i).cloned()).collect();
                page(all, "workspace_users")
            }
            ("GET", "tasks/filter") => {
                // (Our own reader answers: this shows that a question is
                // asked and its answer read, and not what Todoist finds.)
                let mut found = Vec::new();
                let mut w = crate::World::default();
                for (id, (v, _)) in self.objects.iter().filter(|((k, _), (v, _))| k == "items" && !yes(v, "is_deleted")) {
                    w.tasks.extend(crate::model::Task::read(v).map(|t| (id.1.as_str().into(), Arc::new(t))));
                }
                for (id, (v, _)) in self.objects.iter().filter(|((k, _), (v, _))| k == "projects" && !yes(v, "is_deleted")) {
                    w.projects.extend(crate::model::Project::read(v).map(|t| (id.1.as_str().into(), Arc::new(t))));
                }
                w.user.id = self.me().into();
                let now = self.now();
                let c = Context::new(now.clone(), &w.user);
                let against = crate::filter::Against::new(&w, &now);
                for p in crate::filter::read(asked("query").unwrap_or(""), &c) {
                    let Ok(n) = p.what else { return Some((400, refusal("INVALID_SEARCH_QUERY", 90, 400, "The search query is incorrect"))) };
                    found.extend(w.tasks.values().filter(|t| w.listed(t) && against.holds(&n, t)).filter_map(|t| self.get("items", &t.id).cloned()));
                }
                page(found, "results")
            }
            (_, p) if p.starts_with("templates/") => {
                let parts: Vec<&str> = p.split('/').collect();
                let of = |id: &str| self.templates.iter().position(|t| text(t, "id") == id);
                match (method, &parts[..]) {
                    ("GET", ["templates", id, "preview"]) => match of(id) {
                        Some(i) => Some((200, json!({ "template_type": "project", "projects": [], "sections": self.templates[i]["sections"], "items": self.templates[i]["items"] }))),
                        None => not_found,
                    },
                    ("POST", ["templates", id, "use"]) => {
                        let Some(t) = of(id).map(|i| self.templates[i].clone()) else { return not_found };
                        let p = match self.run("project_add", &json!({ "name": t["name"], "workspace_id": sent["workspace_id"] })) {
                            Ok(p) => p.unwrap_or_default(),
                            Err(e) => return Some((403, e)),
                        };
                        self.pour(&t, &p);
                        Some((200, json!({ "template_type": "project", "projects": [self.get("projects", &p)] })))
                    }
                    ("DELETE", ["templates", "user", id]) => match of(id) {
                        Some(i) => {
                            self.templates.remove(i);
                            Some((200, Value::Null))
                        }
                        None => not_found,
                    },
                    _ => not_found,
                }
            }
            _ => None,
        }
    }

    /// Puts a template's sections and tasks into a project.
    fn pour(&mut self, t: &Value, project: &str) {
        let mut new: HashMap<String, String> = HashMap::new();
        for s in t["sections"].as_array().into_iter().flatten() {
            if let Ok(Some(id)) = self.run("section_add", &json!({ "project_id": project, "name": s["name"] })) {
                new.insert(text(s, "id").into(), id);
            }
        }
        for i in t["items"].as_array().into_iter().flatten() {
            let at = |k: &str| i[k].as_str().and_then(|p| new.get(p)).map_or(Value::Null, |p| json!(p));
            let args =
                json!({ "project_id": project, "section_id": at("section_id"), "parent_id": at("parent_id"), "content": i["content"], "priority": i["priority"], "description": i["description"] });
            if let Ok(Some(id)) = self.run("item_add", &args) {
                new.insert(text(i, "id").into(), id);
            }
        }
    }

    fn stats(&self) -> Value {
        let today = self.now().date();
        let tz = self.now().time_zone().clone();
        let done = |from: Date, to: Date| -> (i64, Vec<Value>) {
            let mut by: BTreeMap<String, i64> = BTreeMap::new();
            let done = self.objects.iter().filter(|((k, _), (v, _))| k == "items" && yes(v, "checked")).map(|(_, (v, _))| v);
            let once = done.filter_map(|v| Some((text(v, "project_id").to_owned(), text(v, "completed_at").parse::<Timestamp>().ok()?)));
            for (project, at) in once.chain(self.turns.iter().cloned()) {
                let day = at.to_zoned(tz.clone()).date();
                if day >= from && day <= to {
                    *by.entry(project).or_default() += 1;
                }
            }
            (by.values().sum(), by.into_iter().map(|(id, n)| json!({ "id": id, "completed": n })).collect())
        };
        // (Days from before the account's own tasks, so that there is
        // something to draw.)
        let made_up = [0, 0, 4, 6, 2, 7, 3];
        let days: Vec<Value> = (0..7)
            .map(|n| {
                let d = plus(today, -n);
                let (count, items) = done(d, d);
                let more = made_up[n as usize];
                json!({ "date": d.to_string(), "items": items, "total_completed": count + more })
            })
            .collect();
        let monday = plus(today, -(today.weekday().to_monday_zero_offset() as i32));
        let weeks: Vec<Value> = (0..4)
            .map(|n| {
                let from = plus(monday, -7 * n);
                let (count, items) = done(from, plus(from, 6));
                json!({ "from": from.to_string(), "to": plus(from, 6).to_string(), "items": items, "total_completed": count + [6, 21, 27, 14][n as usize] })
            })
            .collect();
        let streak = |n: i64, from: i32| json!({ "count": n, "start": plus(today, from).to_string(), "end": plus(today, from + n as i32 - 1).to_string() });
        let graph: Vec<Value> = (0..7).map(|n| json!({ "date": plus(today, n - 6).to_string(), "karma_avg": 1100 + n * 17 })).collect();
        let user = self.singles.get("user").map(|u| u.0.clone()).unwrap_or_default();
        let goal = |k: &str, of: &Value| self.goals.get(k).cloned().unwrap_or_else(|| of.clone());
        json!({
            "days_items": days, "week_items": weeks, "project_colors": {}, "completed_count": 312, "karma": 1202.0, "karma_trend": "up", "karma_graph_data": graph, "karma_last_update": 9.0, "karma_update_reasons": [],
            "goals": {
                "user": user["full_name"], "user_id": user["id"], "daily_goal": goal("daily_goal", &json!(5)), "weekly_goal": goal("weekly_goal", &json!(25)), "ignore_days": goal("ignore_days", &json!([6, 7])),
                "vacation_mode": goal("vacation_mode", &json!(0)), "karma_disabled": goal("karma_disabled", &json!(0)),
                "current_daily_streak": streak(3, -2), "last_daily_streak": streak(5, -12), "max_daily_streak": streak(11, -60), "current_weekly_streak": streak(2, -13), "last_weekly_streak": streak(1, -40), "max_weekly_streak": streak(6, -90)
            }
        })
    }
}

/// Doist's templates, as far as there are any here.
pub fn library() -> Vec<Value> {
    let one = |id: &str, name: &str, about: &str, sections: &[(&str, &[&str])]| {
        let mut items = Vec::new();
        let mut list = Vec::new();
        for (s, (name, tasks)) in sections.iter().enumerate() {
            let sid = format!("{id}-s{s}");
            list.push(json!({ "id": sid, "name": name, "section_order": s + 1, "order_key": null }));
            for (n, t) in tasks.iter().enumerate() {
                items.push(json!({ "id": format!("{sid}-{n}"), "section_id": sid, "parent_id": null, "content": t, "description": "", "priority": 1, "child_order": n + 1, "order_key": null }));
            }
        }
        json!({ "id": id, "name": name, "about": about, "own": false, "team": false, "sections": list, "items": items })
    };
    vec![
        one(
            "moving-house",
            "Moving house",
            "Everything between signing and unpacking",
            &[
                ("Two months before", &["Give notice", "Ask three movers for a price", "Sort the attic"]),
                ("The week itself", &["Read the meters", "Hand in the keys"]),
                ("Afterwards", &["Change the address at the bank"]),
            ],
        ),
        one("packing-list", "Packing list", "What goes into the bag, by kind", &[("Clothes", &["Rain jacket", "Socks"]), ("Papers", &["Passport", "Tickets"])]),
        one("meeting-notes", "Meeting agenda", "Topics, decisions and who does what", &[("Topics", &["Last week"]), ("Decisions", &[]), ("To do", &["Send the minutes"])]),
        one("weekly-review", "Weekly review", "Look back and plan the week ahead", &[("Look back", &["What went well?", "What is left?"]), ("Look ahead", &["Pick three things for the week"])]),
    ]
}

/// What the account that shares has beyond the ordinary one: people, a
/// team with a folder, notifications, places.
pub fn share(s: &mut State, trip: &str, worktop: &str, ferry: &str, tent: &str) {
    let run = |s: &mut State, kind: &str, args: Value| s.run(kind, &args).unwrap_or_else(|e| panic!("{kind} {args}: {e}")).unwrap_or_default();
    for (id, name, email) in [("4712", "Mona Example", "mona@example.org"), ("4713", "Joost Example", "joost@example.org"), ("4714", "Ada Example", "ada@example.org")] {
        s.put("collaborators", id, json!({ "id": id, "email": email, "full_name": name, "timezone": "Europe/Amsterdam", "image_id": (id == "4712").then_some("mona") }));
    }
    s.change("projects", trip, |p| (p["is_shared"], p["can_assign_tasks"]) = (json!(true), json!(true))).unwrap();
    s.member(trip, "4711", "active", None);
    s.member(trip, "4712", "active", None);
    s.member(trip, "4713", "invited", None);
    let mona = |t: &mut Value| (t["responsible_uid"], t["assigned_by_uid"]) = (json!("4712"), json!("4711"));
    s.change("items", tent, mona).unwrap();
    s.change("items", ferry, |t| (t["responsible_uid"], t["assigned_by_uid"]) = (json!("4711"), json!("4712"))).unwrap();
    let limits = json!({ "current": { "plan_name": "business", "max_projects": 500, "max_folders_per_workspace": 100, "calendar_layout": true, "table_layout": true, "project_icons": true, "reminders": true, "durations": true, "deadlines": true, "activity_log": true, "activity_log_limit": -1, "max_collaborators": 250, "templates": true, "email_forwarding": true, "workspace_filters": true, "max_workspace_filters": 50 }, "next": null });
    s.put("workspaces", "90001", json!({ "id": "90001", "name": "Harbour Studio", "description": "", "creator_id": "4712", "created_at": s.stamp(), "is_deleted": false, "is_collapsed": false, "role": "MEMBER", "plan": "BUSINESS", "pending_invitations": [], "is_link_sharing_enabled": false, "is_guest_allowed": true, "invite_code": null, "limits": limits, "properties": {} }));
    for (id, name, email, role) in [("4711", "Sam Example", "sam@example.org", "MEMBER"), ("4712", "Mona Example", "mona@example.org", "ADMIN"), ("4714", "Ada Example", "ada@example.org", "MEMBER")] {
        s.put(
            "workspace_users",
            &format!("90001:{id}"),
            json!({ "workspace_id": "90001", "user_id": id, "user_email": email, "full_name": name, "timezone": "Europe/Amsterdam", "role": role, "image_id": (id == "4712").then_some("mona"), "is_deleted": false }),
        );
    }
    let clients = run(s, "folder_add", json!({ "name": "Clients", "workspace_id": "90001" }));
    let team = |s: &mut State, name: &str, color: &str, folder: Option<&str>, icon: Value| {
        let p = run(s, "project_add", json!({ "name": name, "color": color, "workspace_id": "90001", "folder_id": folder, "icon": icon }));
        s.change("projects", &p, |p| (p["is_shared"], p["can_assign_tasks"], p["role"], p["access"]) = (json!(true), json!(true), json!("ADMIN"), json!({ "visibility": "team" }))).unwrap();
        for (who, role) in [("4711", "ADMIN"), ("4712", "CREATOR"), ("4714", "READ_WRITE")] {
            s.member(&p, who, "active", Some(role));
        }
        p
    };
    let site = team(s, "New website", "blue", Some(&clients), json!("laptop"));
    team(s, "Brand book", "magenta", Some(&clients), Value::Null);
    let office = team(s, "Office", "teal", None, json!("house"));
    let today = s.now().date();
    let day = |n: i32| json!({ "date": plus(today, n).to_string() });
    let home = run(s, "section_add", json!({ "project_id": site, "name": "Home page" }));
    let hero = run(s, "item_add", json!({ "project_id": site, "section_id": home, "content": "Write the first line", "responsible_uid": "4711", "due": day(1), "priority": 3 }));
    run(s, "item_add", json!({ "project_id": site, "section_id": home, "content": "Photos of the harbour at dawn", "responsible_uid": "4714", "due": day(3) }));
    run(s, "item_add", json!({ "project_id": site, "content": "Choose where it is hosted", "responsible_uid": "4712" }));
    let coffee = run(s, "item_add", json!({ "project_id": office, "content": "Descale the coffee machine", "due": day(0) }));
    for t in [&hero, &coffee] {
        s.change("items", t, |t| (t["added_by_uid"], t["assigned_by_uid"]) = (json!("4712"), json!("4712"))).unwrap();
    }
    run(s, "workspace_filter_add", json!({ "name": "Without an owner", "query": "!assigned & workspace: Harbour Studio", "color": "blue", "workspace_id": "90001" }));
    // What was said about the website as a whole.
    for (who, told, ago, said) in [
        ("4712", json!(["4711", "4714"]), 26, "The harbour wants it live before the season starts.\nSee [their old site](https://example.org/harbour) for the tone."),
        ("4714", json!(["4711", "4712"]), 3, "I have the photos of last summer. Shall I bring them on Thursday?"),
    ] {
        let note = run(s, "note_add", json!({ "project_id": site, "content": said, "uids_to_notify": told }));
        let at = (s.now().timestamp() - jiff::SignedDuration::from_hours(ago)).strftime("%Y-%m-%dT%H:%M:%S.000000Z").to_string();
        s.change("project_notes", &note, |n| (n["posted_uid"], n["posted_at"]) = (json!(who), json!(at))).unwrap();
    }
    // What Mona wrote.
    let note = run(s, "note_add", json!({ "item_id": ferry, "content": "The one of 10:30 is full. @Sam Example, is 12:00 all right?" }));
    s.change("notes", &note, |n| (n["posted_uid"], n["reactions"]) = (json!("4712"), json!({ "👍": ["4711"], "🎉": ["4712", "4711"] }))).unwrap();
    s.notice("item_assigned", "4712", json!({ "item_id": ferry, "item_content": "Book the ferry", "project_id": trip, "assigned_by_uid": "4712", "responsible_uid": "4711" }));
    s.notice(
        "note_added",
        "4712",
        json!({ "item_id": ferry, "item_content": "Book the ferry", "note_content": "The one of 10:30 is full. @Sam Example, is 12:00 all right?", "note_id": note, "project_id": trip }),
    );
    s.notice("share_invitation_sent", "4714", json!({ "invitation_id": "8801", "invitation_secret": "standin-secret", "project_name": "Band practice", "project_id": "6x999999Vw", "state": "invited", "from_user": { "id": "4714", "full_name": "Ada Example", "email": "ada@example.org" } }));
    s.notice("item_completed", "4714", json!({ "item_id": coffee, "item_content": "Order the paper", "project_id": office }));
    let old = s.which("live_notifications", |n| text(n, "notification_type") == "item_completed").pop().unwrap();
    s.change("live_notifications", &old, |n| n["is_unread"] = json!(false)).unwrap();
    // (Of the hours before anybody signs in.)
    for (i, n) in s.which("live_notifications", |_| true).into_iter().enumerate() {
        let at = s.now().timestamp() - jiff::SignedDuration::from_hours(2 + i as i64);
        s.change("live_notifications", &n, |n| n["created_at"] = json!(at.strftime("%Y-%m-%dT%H:%M:%S.000000Z").to_string())).unwrap();
    }
    // Places.
    for l in [["Garden centre", "52.3702", "4.8952"], ["Home", "52.0907", "5.1214"]] {
        s.put("locations", &l.join("|"), json!(l));
    }
    run(s, "reminder_add", json!({ "item_id": worktop, "type": "location", "name": "Garden centre", "loc_lat": "52.3702", "loc_long": "4.8952", "loc_trigger": "on_enter", "radius": 100 }));
}

/// The places Photon would find.
pub fn photon(words: &str) -> Value {
    let words = words.to_lowercase();
    let all = [("Garden centre De Linde", "Dorpsstraat", "Utrecht", 5.12, 52.09), ("Harbour", "Kade", "Den Helder", 4.76, 52.96), ("Harbour Street", "", "Ramsgate", 1.42, 51.33)];
    let found: Vec<Value> = all
        .iter()
        .filter(|p| p.0.to_lowercase().contains(&words))
        .map(|p| json!({ "type": "Feature", "geometry": { "type": "Point", "coordinates": [p.3, p.4] }, "properties": { "name": p.0, "street": p.1, "city": p.2, "country": "Netherlands" } }))
        .collect();
    json!({ "type": "FeatureCollection", "features": found })
}
