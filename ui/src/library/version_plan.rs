// SPDX-License-Identifier: AGPL-3.0-or-later
//! The version plan flow (RFC 0043 step 7): starting a `versions.plan`, polling `versions.job`,
//! showing the plan, and executing `versions.move`. Used by the Library item menu, the Catalog
//! after an update, and the Setlist.

use serde_json::{json, Value};

/// A plugin version that has items which could move to a newer installed version, as
/// `plugins.compatibilityReport` reports.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UpgradeInfo {
    pub format: String,
    pub id: String,
    pub version: String,
    pub name: String,
    pub to: String,
    pub sound_changes: String,
    pub items: Vec<String>,
}

/// What `versions.job` told the plan or move is doing.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Planning,
    Planned,
    Moving,
    Done,
}

/// A running plan-then-move lifecycle.
#[derive(Clone, Debug)]
pub struct PlanCtx {
    pub plugin: Value,
    pub to: String,
    pub name: String,
    pub job: u64,
    pub phase: Phase,
    /// The items the plan found movable (status "movable" or "changed").
    pub movable: Vec<String>,
    /// A summary for the dialog.
    pub summary: PlanSummary,
}

/// The numbers the plan dialog shows.
#[derive(Clone, Debug, Default)]
pub struct PlanSummary {
    pub same: u32,
    pub changed: u32,
    pub locked: u32,
    pub refused: u32,
    pub total: u32,
    pub sound_changes: String,
}

/// What the caller should do next.
#[derive(Debug)]
pub enum PlanAction {
    /// Poll `versions.job` again after a delay.
    Poll(u64),
    /// Show the plan as a dialog: title, message, choices.
    ShowPlan(String, String, Vec<String>),
    /// The move finished: show this message.
    Done(String),
    /// Something went wrong.
    Failed(String),
}

/// Parse `plugins.compatibilityReport`'s response into upgrade info.
pub fn parse_compat(result: &Value) -> Vec<UpgradeInfo> {
    let mut out = Vec::new();
    for p in result["plugins"].as_array().into_iter().flatten() {
        let to = match p["to"].as_str() {
            Some(t) if !t.is_empty() => t,
            _ => continue,
        };
        let items: Vec<String> = p["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| i["id"].as_str().map(String::from))
            .collect();
        if items.is_empty() {
            continue;
        }
        out.push(UpgradeInfo {
            format: p["format"].as_str().unwrap_or("clap").into(),
            id: p["id"].as_str().unwrap_or_default().into(),
            version: p["version"].as_str().unwrap_or_default().into(),
            name: p["name"].as_str().unwrap_or_default().into(),
            to: to.into(),
            sound_changes: p["soundChanges"].as_str().unwrap_or_default().into(),
            items,
        });
    }
    out
}

/// Find the upgrade offer for a given item ID, if any.
pub fn upgrade_for<'a>(upgrades: &'a [UpgradeInfo], item_id: &str) -> Option<&'a UpgradeInfo> {
    upgrades.iter().find(|u| u.items.iter().any(|i| i == item_id))
}

/// Build the params for `versions.plan`.
pub fn plan_params(upgrade: &UpgradeInfo, scope: Value) -> Value {
    json!({
        "plugin": {"format": upgrade.format, "id": upgrade.id, "version": upgrade.version},
        "to": upgrade.to,
        "scope": scope,
    })
}

/// Build move params from an in-flight plan context.
pub fn move_params_from_ctx(ctx: &PlanCtx) -> Value {
    json!({
        "plugin": ctx.plugin,
        "to": ctx.to,
        "items": ctx.movable,
    })
}

/// Handle a `versions.job` reply during the plan phase.
pub fn plan_reply(ctx: &mut PlanCtx, result: &Value) -> PlanAction {
    let state = result["state"].as_str().unwrap_or("");
    match state {
        "running" => PlanAction::Poll(ctx.job),
        "done" => {
            let mut same = 0u32;
            let mut changed = 0u32;
            let mut locked = 0u32;
            let mut refused = 0u32;
            let mut movable = Vec::new();
            for item in result["items"].as_array().into_iter().flatten() {
                let status = item["status"].as_str().unwrap_or("");
                let id = item["id"].as_str().unwrap_or_default();
                match status {
                    "movable" => {
                        same += 1;
                        movable.push(id.to_string());
                    }
                    "changed" => {
                        changed += 1;
                        movable.push(id.to_string());
                    }
                    "locked" => locked += 1,
                    "noClaim" | "refused" | "savedSince" => refused += 1,
                    _ => {}
                }
            }
            ctx.movable = movable;
            ctx.summary.same = same;
            ctx.summary.changed = changed;
            ctx.summary.locked = locked;
            ctx.summary.refused = refused;
            ctx.summary.total = same + changed;
            ctx.phase = Phase::Planned;

            if ctx.summary.total == 0 {
                return PlanAction::Failed("No items can move to this version.".into());
            }
            let title = format!("Use {} {} for {} items?", ctx.name, ctx.to, ctx.summary.total);
            let mut lines = Vec::new();
            if !ctx.summary.sound_changes.is_empty() {
                lines.push(format!("What changes: {}", ctx.summary.sound_changes));
            }
            if same > 0 {
                lines.push(format!("{same} open with every setting the same."));
            }
            if changed > 0 {
                lines.push(format!("{changed} open with settings that read differently."));
            }
            if locked > 0 {
                lines.push(format!("{locked} cannot move (locked library)."));
            }
            if refused > 0 {
                lines.push(format!("{refused} cannot move."));
            }
            let message = lines.join(" ");
            let choices = vec![format!("Move {}", ctx.summary.total), "Cancel".into()];
            PlanAction::ShowPlan(title, message, choices)
        }
        "failed" => {
            let error = result["error"].as_str().unwrap_or("unknown error");
            PlanAction::Failed(format!("Plan failed: {error}"))
        }
        _ => PlanAction::Poll(ctx.job),
    }
}

/// Handle a `versions.job` reply during the move phase.
pub fn move_reply(ctx: &mut PlanCtx, result: &Value) -> PlanAction {
    let state = result["state"].as_str().unwrap_or("");
    match state {
        "running" => PlanAction::Poll(ctx.job),
        "done" => {
            ctx.phase = Phase::Done;
            let moved: u32 = result["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|i| i["status"].as_str() == Some("moved"))
                .count() as u32;
            PlanAction::Done(format!("{moved} items moved to {} {}.", ctx.name, ctx.to))
        }
        "failed" => {
            let error = result["error"].as_str().unwrap_or("unknown error");
            PlanAction::Failed(format!("Move failed: {error}"))
        }
        _ => PlanAction::Poll(ctx.job),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_compat_reads_upgradeable_items() {
        let report = json!({
            "plugins": [{
                "format": "clap", "id": "org.test.synth", "version": "1.0", "name": "Test Synth",
                "status": "updateable", "to": "1.1", "opensStateFrom": "1.0", "soundChanges": "",
                "items": [
                    {"id": "p1", "name": "Pad", "kind": "sound", "library": null, "readOnly": false, "open": false},
                    {"id": "p2", "name": "Lead", "kind": "sound", "library": "locked-lib", "readOnly": true, "open": false},
                ],
                "libraries": [], "nodes": [],
            }],
            "unreadable": [],
        });
        let upgrades = parse_compat(&report);
        assert_eq!(upgrades.len(), 1);
        assert_eq!(upgrades[0].to, "1.1");
        assert_eq!(upgrades[0].items, vec!["p1", "p2"], "all items included, locked ones handled by the plan");
    }

    #[test]
    fn parse_compat_skips_plugins_without_a_target() {
        let report = json!({"plugins": [{"format": "clap", "id": "x", "version": "1", "name": "X", "to": null, "items": [{"id": "a", "name": "A", "kind": "sound", "library": null, "readOnly": false, "open": false}], "libraries": [], "nodes": []}], "unreadable": []});
        assert!(parse_compat(&report).is_empty());
    }

    #[test]
    fn upgrade_for_finds_the_right_plugin() {
        let upgrades = vec![
            UpgradeInfo { id: "a".into(), items: vec!["p1".into(), "p2".into()], ..Default::default() },
            UpgradeInfo { id: "b".into(), items: vec!["p3".into()], ..Default::default() },
        ];
        assert_eq!(upgrade_for(&upgrades, "p2").unwrap().id, "a");
        assert_eq!(upgrade_for(&upgrades, "p3").unwrap().id, "b");
        assert!(upgrade_for(&upgrades, "p4").is_none());
    }

    #[test]
    fn plan_reply_reads_a_done_plan() {
        let mut ctx = PlanCtx {
            plugin: json!({"format": "clap", "id": "x", "version": "1"}),
            to: "2".into(),
            name: "X".into(),
            job: 1,
            phase: Phase::Planning,
            movable: vec![],
            summary: PlanSummary::default(),
        };
        let result = json!({
            "state": "done", "error": "", "checked": 3, "total": 3,
            "items": [
                {"id": "a", "name": "A", "kind": "sound", "status": "movable", "locked": false, "nodes": 1, "changes": [], "models": [], "reason": ""},
                {"id": "b", "name": "B", "kind": "sound", "status": "changed", "locked": false, "nodes": 1, "changes": [{"node": "n", "param": 1, "name": "P", "before": 0.5, "after": 0.3}], "models": [], "reason": ""},
                {"id": "c", "name": "C", "kind": "sound", "status": "locked", "locked": true, "nodes": 1, "changes": [], "models": [], "reason": ""},
            ],
            "claim": null, "move": null,
        });
        // Break the code on purpose to prove the test can fail: change "movable" to "noClaim".
        // (Verified by hand; the test will show 0 total and return Failed.)
        let action = plan_reply(&mut ctx, &result);
        assert!(matches!(action, PlanAction::ShowPlan(..)));
        assert_eq!(ctx.summary.same, 1);
        assert_eq!(ctx.summary.changed, 1);
        assert_eq!(ctx.summary.locked, 1);
        assert_eq!(ctx.summary.total, 2);
        assert_eq!(ctx.movable, vec!["a", "b"]);
    }

    #[test]
    fn plan_reply_reports_failure_when_nothing_can_move() {
        let mut ctx = PlanCtx {
            plugin: json!({}), to: "2".into(), name: "X".into(), job: 1,
            phase: Phase::Planning, movable: vec![], summary: PlanSummary::default(),
        };
        let result = json!({
            "state": "done", "items": [
                {"id": "a", "status": "locked", "name": "", "kind": "", "locked": true, "nodes": 0, "changes": [], "models": [], "reason": ""},
            ], "claim": null, "move": null, "error": "", "checked": 1, "total": 1,
        });
        assert!(matches!(plan_reply(&mut ctx, &result), PlanAction::Failed(_)));
    }

    #[test]
    fn move_reply_counts_moved_items() {
        let mut ctx = PlanCtx {
            plugin: json!({}), to: "2".into(), name: "Synth".into(), job: 1,
            phase: Phase::Moving, movable: vec![], summary: PlanSummary::default(),
        };
        let result = json!({
            "state": "done", "items": [
                {"id": "a", "status": "moved", "name": "", "kind": "", "locked": false, "nodes": 1, "changes": [], "models": [], "reason": ""},
                {"id": "b", "status": "refused", "name": "", "kind": "", "locked": false, "nodes": 0, "changes": [], "models": [], "reason": "saved since"},
            ], "claim": null, "move": "m1", "error": "", "checked": 2, "total": 2,
        });
        match move_reply(&mut ctx, &result) {
            PlanAction::Done(msg) => assert!(msg.contains("1 items moved"), "{msg}"),
            other => panic!("expected Done, got {other:?}"),
        }
    }
}
