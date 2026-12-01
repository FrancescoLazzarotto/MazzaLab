//! `mazzalab diff`: what differs between two versions of a show.
//!
//! Cues are matched by id, so a cue that was renumbered, renamed or moved is
//! still the same cue. The comparison reads each cue and the settings as JSON,
//! which is what the show file holds, so a field is "changed" exactly when
//! the file would differ.

use std::collections::{HashMap, HashSet};

use mazzalab_core::{Cue, CueId, Workspace};
use serde_json::{Map, Value, json};

/// Where a cue sits.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    /// The cue list, by id.
    list: CueId,
    /// The list or group that holds it directly.
    container: CueId,
}

struct Side<'a> {
    cues: HashMap<CueId, (&'a Cue, Place)>,
    /// The cues of each container (list or group), in order.
    order: HashMap<CueId, Vec<CueId>>,
    /// A name for each container.
    names: HashMap<CueId, String>,
}

impl<'a> Side<'a> {
    fn of(workspace: &'a Workspace) -> Self {
        let mut side = Self {
            cues: HashMap::new(),
            order: HashMap::new(),
            names: HashMap::new(),
        };
        for list in &workspace.cue_lists {
            side.names.insert(list.id, list.name.clone());
            side.walk(&list.cues, list.id, list.id);
        }
        side
    }

    fn walk(&mut self, cues: &'a [Cue], list: CueId, container: CueId) {
        let order = self.order.entry(container).or_default();
        order.extend(cues.iter().map(|cue| cue.id));
        for cue in cues {
            self.cues.insert(cue.id, (cue, Place { list, container }));
            if !cue.children().is_empty() {
                self.names
                    .insert(cue.id, format!("group {}", describe(cue)));
                self.walk(cue.children(), list, cue.id);
            }
        }
    }

    fn place_name(&self, place: &Place) -> String {
        let list = self.names.get(&place.list).cloned().unwrap_or_default();
        if place.container == place.list {
            list
        } else {
            let group = self
                .names
                .get(&place.container)
                .cloned()
                .unwrap_or_default();
            format!("{list} / {group}")
        }
    }
}

/// `5 Thunder [Audio]`.
fn describe(cue: &Cue) -> String {
    format!(
        "{} {} [{}]",
        cue.number.as_deref().unwrap_or("-"),
        cue.display_name(),
        cue.type_name()
    )
}

/// A cue in the report.
fn cue_json(cue: &Cue, place: &str) -> Value {
    json!({
        "id": cue.id,
        "number": cue.number,
        "name": cue.display_name(),
        "type": cue.type_name(),
        "where": place,
    })
}

/// What differs between two shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Diff {
    pub json: Map<String, Value>,
    pub lines: Vec<String>,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

/// The cues of `container` in `b` that are not in the longest run that keeps
/// the order they have in `a`: the ones that were moved within it.
fn reordered(a: &[CueId], b: &[CueId]) -> Vec<CueId> {
    let in_a: HashMap<&CueId, usize> = a
        .iter()
        .enumerate()
        .map(|(index, id)| (id, index))
        .collect();
    // The positions in `a` of the cues both have, in the order of `b`.
    let common: Vec<(CueId, usize)> = b
        .iter()
        .filter_map(|id| in_a.get(id).map(|at| (*id, *at)))
        .collect();
    // The longest increasing run of those positions.
    let mut best: Vec<usize> = vec![1; common.len()];
    let mut before: Vec<Option<usize>> = vec![None; common.len()];
    for index in 0..common.len() {
        for earlier in 0..index {
            if common[earlier].1 < common[index].1 && best[earlier] + 1 > best[index] {
                best[index] = best[earlier] + 1;
                before[index] = Some(earlier);
            }
        }
    }
    let mut kept = HashSet::new();
    let mut at = (0..common.len()).max_by_key(|index| (best[*index], std::cmp::Reverse(*index)));
    while let Some(index) = at {
        kept.insert(common[index].0);
        at = before[index];
    }
    common
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| !kept.contains(id))
        .collect()
}

/// A value for a line of text: short, one line.
fn show_value(value: Option<&Value>) -> String {
    let text = match value {
        None => "(none)".to_owned(),
        Some(Value::String(text)) => format!("{text:?}"),
        Some(other) => other.to_string(),
    };
    if text.chars().count() > 60 {
        format!("{}…", text.chars().take(59).collect::<String>())
    } else {
        text
    }
}

/// The top-level fields of two JSON objects that differ, in key order.
fn changed_fields(
    a: &Value,
    b: &Value,
    skip: &[&str],
) -> Vec<(String, Option<Value>, Option<Value>)> {
    let empty = Map::new();
    let (a, b) = (
        a.as_object().unwrap_or(&empty),
        b.as_object().unwrap_or(&empty),
    );
    let mut keys: Vec<&String> = a
        .keys()
        .chain(b.keys())
        .filter(|key| !skip.contains(&key.as_str()))
        .collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter(|key| a.get(*key) != b.get(*key))
        .map(|key| (key.clone(), a.get(key).cloned(), b.get(key).cloned()))
        .collect()
}

pub fn diff(a: &Workspace, b: &Workspace) -> Diff {
    let mut out = Diff::default();
    let mut json = Map::new();

    if a.name != b.name {
        out.lines
            .push(format!("Show name: {:?} -> {:?}", a.name, b.name));
        json.insert("name".into(), json!({ "from": a.name, "to": b.name }));
    }

    // Cue lists.
    let mut lists = Map::new();
    let mut list_lines = Vec::new();
    let (added, removed, changed): (Vec<_>, Vec<_>, Vec<_>) = {
        let in_a: HashMap<CueId, &mazzalab_core::CueList> =
            a.cue_lists.iter().map(|list| (list.id, list)).collect();
        let in_b: HashMap<CueId, &mazzalab_core::CueList> =
            b.cue_lists.iter().map(|list| (list.id, list)).collect();
        (
            b.cue_lists
                .iter()
                .filter(|list| !in_a.contains_key(&list.id))
                .collect(),
            a.cue_lists
                .iter()
                .filter(|list| !in_b.contains_key(&list.id))
                .collect(),
            b.cue_lists
                .iter()
                .filter_map(|list| in_a.get(&list.id).map(|before| (*before, list)))
                .collect(),
        )
    };
    let mut changed_json = Vec::new();
    for list in &added {
        list_lines.push(format!(
            "  + {}{}",
            list.name,
            if list.cart { " (cart)" } else { "" }
        ));
    }
    for list in &removed {
        list_lines.push(format!("  - {}", list.name));
    }
    for (before, after) in &changed {
        let mut what = Vec::new();
        if before.name != after.name {
            what.push(format!("renamed from {:?}", before.name));
        }
        if before.cart != after.cart {
            what.push(if after.cart {
                "became a cart".into()
            } else {
                "stopped being a cart".to_owned()
            });
        }
        if !what.is_empty() {
            list_lines.push(format!("  ~ {}: {}", after.name, what.join(", ")));
            changed_json.push(json!({ "id": after.id, "name": after.name, "was": before.name, "cart": { "from": before.cart, "to": after.cart } }));
        }
    }
    // The order of the lists they share.
    let shared_b: Vec<CueId> = b
        .cue_lists
        .iter()
        .map(|list| list.id)
        .filter(|id| a.cue_lists.iter().any(|list| list.id == *id))
        .collect();
    let shared_a: Vec<CueId> = a
        .cue_lists
        .iter()
        .map(|list| list.id)
        .filter(|id| shared_b.contains(id))
        .collect();
    if shared_a != shared_b {
        list_lines.push("  ~ the order of the lists changed".into());
        lists.insert("reordered".into(), json!(true));
    }
    if !list_lines.is_empty() {
        out.lines.push("Cue lists:".into());
        out.lines.extend(list_lines);
        lists.insert(
            "added".into(),
            json!(
                added
                    .iter()
                    .map(|list| json!({ "id": list.id, "name": list.name, "cart": list.cart }))
                    .collect::<Vec<_>>()
            ),
        );
        lists.insert(
            "removed".into(),
            json!(
                removed
                    .iter()
                    .map(|list| json!({ "id": list.id, "name": list.name }))
                    .collect::<Vec<_>>()
            ),
        );
        lists.insert("changed".into(), json!(changed_json));
        json.insert("lists".into(), Value::Object(lists));
    }

    // Cues.
    let (side_a, side_b) = (Side::of(a), Side::of(b));
    let mut cue_lines = Vec::new();
    let (mut added_json, mut removed_json, mut moved_json, mut changed_cues) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    // Reordered within a container, by cue.
    let mut reordered_ids: HashSet<CueId> = HashSet::new();
    for (container, ids_b) in &side_b.order {
        if let Some(ids_a) = side_a.order.get(container) {
            // Only the cues that are in this container on both sides.
            let ids_a: Vec<CueId> = ids_a
                .iter()
                .copied()
                .filter(|id| {
                    side_b
                        .cues
                        .get(id)
                        .is_some_and(|(_, place)| place.container == *container)
                })
                .collect();
            let ids_b: Vec<CueId> = ids_b
                .iter()
                .copied()
                .filter(|id| ids_a.contains(id))
                .collect();
            reordered_ids.extend(reordered(&ids_a, &ids_b));
        }
    }

    // In the order of the new show, then the removed ones in the order of the old.
    let order_b: Vec<CueId> = b
        .cue_lists
        .iter()
        .flat_map(|list| flatten(&list.cues))
        .collect();
    let order_a: Vec<CueId> = a
        .cue_lists
        .iter()
        .flat_map(|list| flatten(&list.cues))
        .collect();
    for id in &order_b {
        let (cue, place) = &side_b.cues[id];
        let here = side_b.place_name(place);
        match side_a.cues.get(id) {
            None => {
                cue_lines.push(format!("  + {} in {here}", describe(cue)));
                added_json.push(cue_json(cue, &here));
            }
            Some((before, was)) => {
                let (mut parts, mut kinds) = (Vec::new(), Vec::new());
                if was.container != place.container {
                    let from = side_a.place_name(was);
                    parts.push(format!("moved from {from} to {here}"));
                    moved_json
                        .push(json!({ "cue": cue_json(cue, &here), "from": from, "to": here }));
                    kinds.push("moved");
                } else if reordered_ids.contains(id) {
                    parts.push(format!("moved within {here}"));
                    moved_json
                        .push(json!({ "cue": cue_json(cue, &here), "from": here, "to": here }));
                    kinds.push("moved");
                }
                let before_value = serde_json::to_value(before).unwrap_or(Value::Null);
                let after_value = serde_json::to_value(cue).unwrap_or(Value::Null);
                let fields = changed_fields(&before_value, &after_value, &["id", "children"]);
                let mut fields_json = Map::new();
                for (key, from, to) in &fields {
                    parts.push(format!(
                        "{key} {} -> {}",
                        show_value(from.as_ref()),
                        show_value(to.as_ref())
                    ));
                    fields_json.insert(key.clone(), json!({ "from": from, "to": to }));
                }
                if !fields.is_empty() {
                    changed_cues
                        .push(json!({ "cue": cue_json(cue, &here), "fields": fields_json }));
                }
                if !parts.is_empty() {
                    let sign = if kinds.contains(&"moved") && fields.is_empty() {
                        ">"
                    } else {
                        "~"
                    };
                    cue_lines.push(format!("  {sign} {}: {}", describe(cue), parts.join("; ")));
                }
            }
        }
    }
    for id in &order_a {
        if !side_b.cues.contains_key(id) {
            let (cue, place) = &side_a.cues[id];
            let here = side_a.place_name(place);
            cue_lines.push(format!("  - {} from {here}", describe(cue)));
            removed_json.push(cue_json(cue, &here));
        }
    }
    if !cue_lines.is_empty() {
        out.lines.push("Cues:".into());
        out.lines.extend(cue_lines);
        json.insert(
            "cues".into(),
            json!({ "added": added_json, "removed": removed_json, "moved": moved_json, "changed": changed_cues }),
        );
    }

    // Settings, by top-level field.
    let settings_a = serde_json::to_value(&a.settings).unwrap_or(Value::Null);
    let settings_b = serde_json::to_value(&b.settings).unwrap_or(Value::Null);
    let settings = changed_fields(&settings_a, &settings_b, &[]);
    if !settings.is_empty() {
        out.lines.push("Settings:".into());
        let mut settings_json = Map::new();
        for (key, from, to) in settings {
            let sign = match (&from, &to) {
                (None, _) => "+",
                (_, None) => "-",
                _ => "~",
            };
            out.lines.push(format!(
                "  {sign} {key}: {} -> {}",
                show_value(from.as_ref()),
                show_value(to.as_ref())
            ));
            settings_json.insert(key, json!({ "from": from, "to": to }));
        }
        json.insert("settings".into(), Value::Object(settings_json));
    }

    out.json = json;
    out
}

/// Every cue id under `cues`, groups opened, depth first.
fn flatten(cues: &[Cue]) -> Vec<CueId> {
    cues.iter()
        .flat_map(|cue| std::iter::once(cue.id).chain(flatten(cue.children())))
        .collect()
}

/// The `--json` form: `{"equal": bool, ...}` with the parts that differ.
pub fn to_json(diff: &Diff) -> Value {
    let mut object = Map::new();
    object.insert("equal".into(), json!(diff.is_empty()));
    object.extend(diff.json.clone());
    Value::Object(object)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mazzalab_core::{AudioCue, CueKind, CueList, GroupCue, WaitCue};
    use std::time::Duration;

    fn wait(number: &str, name: &str) -> Cue {
        Cue::new(CueKind::Wait(WaitCue {
            duration: Duration::from_secs(1),
        }))
        .with_number(number)
        .with_name(name)
    }

    fn show(cues: Vec<Cue>) -> Workspace {
        let mut workspace = Workspace::new("Show");
        workspace.cue_lists[0].cues = cues;
        workspace
    }

    #[test]
    fn the_same_show_is_equal() {
        let a = show(vec![wait("1", "One"), wait("2", "Two")]);
        let d = diff(&a, &a.clone());
        assert!(d.is_empty(), "{:?}", d.lines);
        assert_eq!(to_json(&d), json!({ "equal": true }));
    }

    #[test]
    fn added_and_removed_cues_are_reported_with_where_they_were() {
        let one = wait("1", "One");
        let two = wait("2", "Two");
        let three = wait("3", "Three");
        let a = show(vec![one.clone(), two]);
        let mut b = a.clone();
        b.cue_lists[0].cues = vec![one, three];
        let d = diff(&a, &b);
        assert_eq!(d.lines[0], "Cues:");
        assert!(
            d.lines
                .iter()
                .any(|line| line.starts_with("  + 3 Three [Wait] in"))
        );
        assert!(
            d.lines
                .iter()
                .any(|line| line.starts_with("  - 2 Two [Wait] from"))
        );
        let json = to_json(&d);
        assert_eq!(json["cues"]["added"][0]["number"], "3");
        assert_eq!(json["cues"]["removed"][0]["name"], "Two");
        assert_eq!(json["equal"], false);
    }

    #[test]
    fn a_changed_cue_names_the_fields_that_changed() {
        let a = show(vec![wait("1", "One")]);
        let mut b = a.clone();
        let cue = &mut b.cue_lists[0].cues[0];
        cue.name = "Uno".into();
        cue.post_wait = Duration::from_secs(2);
        cue.number = None;
        let d = diff(&a, &b);
        let line = d.lines.iter().find(|line| line.starts_with("  ~")).unwrap();
        assert!(line.contains("name \"One\" -> \"Uno\""), "{line}");
        assert!(line.contains("post_wait"), "{line}");
        assert!(line.contains("number \"1\" -> (none)"), "{line}");
        let fields = &to_json(&d)["cues"]["changed"][0]["fields"];
        assert_eq!(fields["name"], json!({ "from": "One", "to": "Uno" }));
        assert!(fields.get("id").is_none());
    }

    #[test]
    fn a_cue_in_another_list_or_group_is_moved_and_one_that_changes_place_in_its_list_is_too() {
        let (one, two, three) = (wait("1", "One"), wait("2", "Two"), wait("3", "Three"));
        let group = Cue::new(CueKind::Group(GroupCue {
            children: vec![],
            ..GroupCue::default()
        }))
        .with_number("9")
        .with_name("Box");
        let mut a = show(vec![one.clone(), two.clone(), three.clone(), group.clone()]);
        a.cue_lists.push(CueList::new("Other"));

        // Into a group, and into another list.
        let mut b = a.clone();
        let mut boxed = group.clone();
        if let Some(children) = boxed.children_mut() {
            children.push(two.clone());
        }
        b.cue_lists[0].cues = vec![one.clone(), boxed];
        b.cue_lists[1].cues = vec![three.clone()];
        let d = diff(&a, &b);
        let moves = &to_json(&d)["cues"]["moved"];
        assert_eq!(moves.as_array().unwrap().len(), 2, "{:?}", d.lines);
        assert!(
            d.lines
                .iter()
                .any(|line| line.contains("moved from") && line.contains("Two"))
        );
        assert!(d.lines.iter().any(|line| line.contains("Other")));

        // Order inside one list: one moved cue, not three.
        let mut c = a.clone();
        c.cue_lists[0].cues = vec![two, three, one, group];
        let d = diff(&a, &c);
        let moved = to_json(&d)["cues"]["moved"].as_array().unwrap().len();
        assert_eq!(moved, 1, "{:?}", d.lines);
    }

    #[test]
    fn a_cue_added_before_others_does_not_make_them_moved() {
        let (one, two) = (wait("1", "One"), wait("2", "Two"));
        let a = show(vec![one.clone(), two.clone()]);
        let mut b = a.clone();
        b.cue_lists[0].cues = vec![wait("0", "Zero"), one, two];
        let d = diff(&a, &b);
        assert!(
            to_json(&d)["cues"]["moved"].as_array().unwrap().is_empty(),
            "{:?}",
            d.lines
        );
        assert_eq!(d.lines.len(), 2);
    }

    #[test]
    fn lists_and_settings_are_compared_too() {
        let a = show(vec![]);
        let mut b = a.clone();
        b.name = "Renamed".into();
        b.cue_lists[0].name = "Act 2".into();
        let mut cart = CueList::new("Effects");
        cart.cart = true;
        b.cue_lists.push(cart);
        b.settings.double_go_protection = Duration::from_millis(500);
        b.settings.msc_device_id = Some(4);
        let d = diff(&a, &b);
        let text = d.lines.join("\n");
        assert!(
            text.contains("Show name: \"Show\" -> \"Renamed\""),
            "{text}"
        );
        assert!(text.contains("+ Effects (cart)"), "{text}");
        assert!(text.contains("~ Act 2: renamed from"), "{text}");
        assert!(text.contains("~ double_go_protection"), "{text}");
        assert!(text.contains("+ msc_device_id: (none) -> 4"), "{text}");
        let json = to_json(&d);
        assert_eq!(
            json["settings"]["msc_device_id"],
            json!({ "from": null, "to": 4 })
        );
        assert_eq!(json["name"]["to"], "Renamed");
    }

    #[test]
    fn long_values_are_cut_in_the_text_but_not_in_the_json() {
        let a = show(vec![
            Cue::new(CueKind::Audio(AudioCue::default())).with_number("1"),
        ]);
        let mut b = a.clone();
        b.cue_lists[0].cues[0].notes = "x".repeat(200);
        let d = diff(&a, &b);
        assert!(d.lines[1].chars().count() < 120, "{}", d.lines[1]);
        assert_eq!(
            to_json(&d)["cues"]["changed"][0]["fields"]["notes"]["to"]
                .as_str()
                .unwrap()
                .len(),
            200
        );
    }
}
