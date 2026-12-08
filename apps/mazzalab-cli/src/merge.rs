//! `mazzalab merge`: a three-way merge of shows, for git.
//!
//! The three versions are read as the JSON the show file holds and merged
//! the way a version control system would, with the knowledge that cues,
//! groups and cue lists have ids: a list of things with ids is merged item
//! by item (so two people adding cues in different places, or one editing a
//! cue while the other moves it, merge cleanly), an object is merged field
//! by field, and anything else (a name, a number, a list with no ids) is
//! taken from whichever side changed it.
//!
//! Where both sides changed the same thing differently, or one changed what
//! the other deleted, the merge keeps our side and says so: it is a
//! conflict for a person to look at.

use std::collections::{HashMap, HashSet};

use mazzalab_core::Workspace;
use serde_json::{Map, Value};

/// A merged show and what could not be merged.
#[derive(Debug, Clone, PartialEq)]
pub struct Merged {
    pub workspace: Workspace,
    /// What both sides changed in different ways, one line each; our side
    /// was kept.
    pub conflicts: Vec<String>,
}

pub fn merge(base: &Workspace, ours: &Workspace, theirs: &Workspace) -> Result<Merged, String> {
    let to_value =
        |workspace: &Workspace| serde_json::to_value(workspace).map_err(|e| e.to_string());
    let (base, ours, theirs) = (to_value(base)?, to_value(ours)?, to_value(theirs)?);
    let mut conflicts = Vec::new();
    let merged = Merger {
        path: Vec::new(),
        conflicts: &mut conflicts,
    }
    .value(Some(&base), Some(&ours), Some(&theirs))
    .ok_or("the merge left nothing")?;
    let workspace = serde_json::from_value(merged).map_err(|e| e.to_string())?;
    Ok(Merged {
        workspace,
        conflicts,
    })
}

struct Merger<'a> {
    path: Vec<String>,
    conflicts: &'a mut Vec<String>,
}

/// Whether every item is an object with a string `id`, and there are no
/// two with the same one.
fn has_ids(items: &[Value]) -> bool {
    let mut seen = HashSet::new();
    items.iter().all(|item| {
        item.get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| seen.insert(id.to_owned()))
    })
}

fn id_of(item: &Value) -> &str {
    item.get("id").and_then(Value::as_str).unwrap_or_default()
}

/// `5 Thunder`, or the id, for a line of a report.
fn label(item: &Value) -> String {
    let text = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or("");
    let (number, name) = (text("number"), text("name"));
    match (number.is_empty(), name.is_empty()) {
        (true, true) => id_of(item).to_owned(),
        (false, true) => number.to_owned(),
        (true, false) => name.to_owned(),
        (false, false) => format!("{number} {name}"),
    }
}

impl Merger<'_> {
    fn conflict(&mut self, what: &str) {
        let place = if self.path.is_empty() {
            "the show".to_owned()
        } else {
            self.path.join(" / ")
        };
        self.conflicts.push(format!("{place}: {what}"));
    }

    fn value(
        &mut self,
        base: Option<&Value>,
        ours: Option<&Value>,
        theirs: Option<&Value>,
    ) -> Option<Value> {
        if ours == theirs || base == theirs {
            return ours.cloned();
        }
        if base == ours {
            return theirs.cloned();
        }
        // Both changed it, in different ways.
        match (ours, theirs) {
            (Some(Value::Object(o)), Some(Value::Object(t))) => {
                let empty = Map::new();
                let b = base.and_then(Value::as_object).unwrap_or(&empty);
                Some(Value::Object(self.object(b, o, t)))
            }
            (Some(Value::Array(o)), Some(Value::Array(t))) => {
                let empty = Vec::new();
                let b = base.and_then(Value::as_array).unwrap_or(&empty);
                if has_ids(o) && has_ids(t) && has_ids(b) {
                    Some(Value::Array(self.collection(b, o, t)))
                } else {
                    self.conflict("both sides changed it");
                    ours.cloned()
                }
            }
            (Some(_), Some(_)) => {
                self.conflict("both sides changed it");
                ours.cloned()
            }
            (Some(_), None) => {
                self.conflict("deleted on their side and changed on ours");
                ours.cloned()
            }
            (None, Some(_)) => {
                self.conflict("deleted on our side and changed on theirs");
                theirs.cloned()
            }
            (None, None) => None,
        }
    }

    fn object(
        &mut self,
        base: &Map<String, Value>,
        ours: &Map<String, Value>,
        theirs: &Map<String, Value>,
    ) -> Map<String, Value> {
        let mut keys: Vec<&String> = base
            .keys()
            .chain(ours.keys())
            .chain(theirs.keys())
            .collect();
        keys.sort();
        keys.dedup();
        let mut merged = Map::new();
        for key in keys {
            self.path.push(key.clone());
            let value = self.value(base.get(key), ours.get(key), theirs.get(key));
            self.path.pop();
            if let Some(value) = value {
                merged.insert(key.clone(), value);
            }
        }
        merged
    }

    /// Lists of things with ids: item by item, in an order that keeps what
    /// either side did to it.
    fn collection(&mut self, base: &[Value], ours: &[Value], theirs: &[Value]) -> Vec<Value> {
        let by_id = |items: &'_ [Value]| -> HashMap<String, Value> {
            items
                .iter()
                .map(|item| (id_of(item).to_owned(), item.clone()))
                .collect()
        };
        let (b, o, t) = (by_id(base), by_id(ours), by_id(theirs));
        let mut merged: HashMap<String, Value> = HashMap::new();
        // In the order of the document (ours, then theirs, then what only the
        // base had), so that what is reported comes in a stable order.
        let mut ids: Vec<String> = Vec::new();
        let mut known = HashSet::new();
        for item in ours.iter().chain(theirs).chain(base) {
            let id = id_of(item).to_owned();
            if known.insert(id.clone()) {
                ids.push(id);
            }
        }
        for id in &ids {
            let (in_base, in_ours, in_theirs) = (b.get(id), o.get(id), t.get(id));
            let shown = in_ours
                .or(in_theirs)
                .or(in_base)
                .map(label)
                .unwrap_or_default();
            self.path.push(shown);
            let value = match (in_base, in_ours, in_theirs) {
                (Some(_), None, None) => None,
                // Deleted on one side: gone, unless the other side changed it.
                (Some(base), Some(ours), None) => {
                    if ours == base {
                        None
                    } else {
                        self.conflict("deleted on their side and changed on ours");
                        Some(ours.clone())
                    }
                }
                (Some(base), None, Some(theirs)) => {
                    if theirs == base {
                        None
                    } else {
                        self.conflict("deleted on our side and changed on theirs");
                        Some(theirs.clone())
                    }
                }
                (None, Some(ours), Some(theirs)) if ours == theirs => Some(ours.clone()),
                (base, ours, theirs) => self.value(base, ours, theirs),
            };
            self.path.pop();
            if let Some(value) = value {
                merged.insert(id.clone(), value);
            }
        }

        // The order: a side that did not reorder what was there lets the
        // other's order stand; what one side added goes after the item that
        // came before it on that side.
        let keep = |items: &[Value]| -> Vec<String> {
            items
                .iter()
                .map(|item| id_of(item).to_owned())
                .filter(|id| merged.contains_key(id))
                .collect()
        };
        let common = |order: &[String]| -> Vec<String> {
            order
                .iter()
                .filter(|id| b.contains_key(*id) && o.contains_key(*id) && t.contains_key(*id))
                .cloned()
                .collect()
        };
        let (base_order, our_order, their_order) = (keep(base), keep(ours), keep(theirs));
        let kept_base = common(&base_order);
        let (our_common, their_common) = (common(&our_order), common(&their_order));
        let (skeleton, other) = if our_common == kept_base {
            (their_order, our_order)
        } else {
            if their_common != kept_base && their_common != our_common {
                self.conflict("both sides moved the cues around; our order was kept");
            }
            (our_order, their_order)
        };
        let mut order = skeleton;
        let mut placed: HashSet<String> = order.iter().cloned().collect();
        for (index, id) in other.iter().enumerate() {
            if placed.contains(id) {
                continue;
            }
            // After the nearest item before it on its own side.
            let after = other[..index]
                .iter()
                .rev()
                .find_map(|before| order.iter().position(|known| known == before));
            order.insert(after.map_or(0, |at| at + 1), id.clone());
            placed.insert(id.clone());
        }
        order
            .into_iter()
            .filter_map(|id| merged.remove(&id))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mazzalab_core::{Cue, CueKind, Workspace};

    fn cue(number: &str, name: &str) -> Cue {
        let mut cue = Cue::new(CueKind::Memo).with_number(number);
        cue.name = name.into();
        cue
    }

    fn base() -> Workspace {
        let mut workspace = Workspace::new("Show");
        workspace.cue_lists[0].cues = vec![cue("1", "One"), cue("2", "Two"), cue("3", "Three")];
        workspace
    }

    fn names(workspace: &Workspace) -> Vec<String> {
        workspace.cue_lists[0]
            .cues
            .iter()
            .map(|cue| cue.name.clone())
            .collect()
    }

    #[test]
    fn edits_adds_and_deletes_on_both_sides_merge_cleanly() {
        let base = base();
        let mut ours = base.clone();
        let mut theirs = base.clone();
        // We rename the first cue and add one at the end; they delete the
        // second and add one after the first.
        ours.cue_lists[0].cues[0].name = "Uno".into();
        ours.cue_lists[0].cues.push(cue("4", "Four"));
        theirs.cue_lists[0].cues.remove(1);
        theirs.cue_lists[0].cues.insert(1, cue("1.5", "Between"));

        let merged = merge(&base, &ours, &theirs).unwrap();
        assert!(merged.conflicts.is_empty(), "{:?}", merged.conflicts);
        assert_eq!(
            names(&merged.workspace),
            ["Uno", "Between", "Three", "Four"]
        );
    }

    #[test]
    fn one_side_editing_and_the_other_moving_a_cue_both_stand() {
        let base = base();
        let mut ours = base.clone();
        let mut theirs = base.clone();
        ours.cue_lists[0].cues[2].name = "Tres".into();
        // They move the last cue to the front.
        let last = theirs.cue_lists[0].cues.pop().unwrap();
        theirs.cue_lists[0].cues.insert(0, last);

        let merged = merge(&base, &ours, &theirs).unwrap();
        assert!(merged.conflicts.is_empty(), "{:?}", merged.conflicts);
        assert_eq!(names(&merged.workspace), ["Tres", "One", "Two"]);
    }

    #[test]
    fn settings_and_fields_merge_by_field() {
        let base = base();
        let mut ours = base.clone();
        let mut theirs = base.clone();
        ours.name = "Our name".into();
        ours.cue_lists[0].cues[0].pre_wait = std::time::Duration::from_secs(2);
        theirs.settings.panic_duration = std::time::Duration::from_secs(9);
        theirs.cue_lists[0].cues[0].notes = "from them".into();

        let merged = merge(&base, &ours, &theirs).unwrap();
        assert!(merged.conflicts.is_empty(), "{:?}", merged.conflicts);
        let workspace = merged.workspace;
        assert_eq!(workspace.name, "Our name");
        assert_eq!(
            workspace.settings.panic_duration,
            std::time::Duration::from_secs(9)
        );
        let first = &workspace.cue_lists[0].cues[0];
        assert_eq!(first.pre_wait, std::time::Duration::from_secs(2));
        assert_eq!(first.notes, "from them");
    }

    #[test]
    fn the_same_change_on_both_sides_is_not_a_conflict() {
        let base = base();
        let mut ours = base.clone();
        ours.cue_lists[0].cues[1].name = "Deux".into();
        let merged = merge(&base, &ours, &ours.clone()).unwrap();
        assert!(merged.conflicts.is_empty());
        assert_eq!(merged.workspace, ours);
    }

    #[test]
    fn different_changes_to_one_thing_are_conflicts_and_ours_is_kept() {
        let base = base();
        let mut ours = base.clone();
        let mut theirs = base.clone();
        ours.cue_lists[0].cues[0].name = "Ours".into();
        theirs.cue_lists[0].cues[0].name = "Theirs".into();
        // And one side edits a cue the other deletes.
        ours.cue_lists[0].cues[1].name = "Edited".into();
        theirs.cue_lists[0].cues.remove(1);

        let merged = merge(&base, &ours, &theirs).unwrap();
        assert_eq!(merged.conflicts.len(), 2, "{:?}", merged.conflicts);
        assert!(
            merged.conflicts[0].contains("1 Ours"),
            "{:?}",
            merged.conflicts
        );
        assert!(
            merged
                .conflicts
                .iter()
                .any(|line| line.contains("deleted on their side"))
        );
        assert_eq!(names(&merged.workspace), ["Ours", "Edited", "Three"]);
    }

    #[test]
    fn a_deletion_on_one_side_and_nothing_on_the_other_removes_the_cue() {
        let base = base();
        let mut theirs = base.clone();
        theirs.cue_lists[0].cues.remove(0);
        let merged = merge(&base, &base.clone(), &theirs).unwrap();
        assert!(merged.conflicts.is_empty());
        assert_eq!(names(&merged.workspace), ["Two", "Three"]);
    }

    fn children(workspace: &mut Workspace) -> &mut Vec<Cue> {
        match &mut workspace.cue_lists[0].cues[3].kind {
            CueKind::Group(group) => &mut group.children,
            _ => unreachable!(),
        }
    }

    #[test]
    fn cues_inside_groups_merge_too() {
        let mut base = base();
        let mut group = Cue::new(CueKind::Group(Default::default())).with_number("G");
        if let CueKind::Group(inner) = &mut group.kind {
            inner.children = vec![cue("G1", "Inner one"), cue("G2", "Inner two")];
        }
        base.cue_lists[0].cues.push(group);
        let (mut ours, mut theirs) = (base.clone(), base.clone());
        children(&mut ours)[0].name = "Edited".into();
        children(&mut theirs).push(cue("G3", "Inner three"));

        let merged = merge(&base, &ours, &theirs).unwrap();
        assert!(merged.conflicts.is_empty(), "{:?}", merged.conflicts);
        let CueKind::Group(group) = &merged.workspace.cue_lists[0].cues[3].kind else {
            panic!("not a group");
        };
        let inner: Vec<&str> = group.children.iter().map(|cue| cue.name.as_str()).collect();
        assert_eq!(inner, ["Edited", "Inner two", "Inner three"]);
    }
}
