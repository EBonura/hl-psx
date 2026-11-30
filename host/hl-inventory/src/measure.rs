//! Deliverable C: the payoff curve. Monster classes whose SDK Spawn calls
//! MonsterInit run schedules; a class is "runnable on schedules" when every task
//! type in its reachable schedules is implemented by the port. The greedy order
//! picks, each step, the task type that makes the most placements runnable (ties
//! and zero-gain steps: the task most placements still wait on).
//!
//! Reads inventory.db through the sqlite3 command line (no SQL crate needed).

use crate::row;
use crate::tsv::Table;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

fn q(db: &Path, sql: &str) -> Result<Vec<Vec<String>>, String> {
    let o = Command::new("sqlite3")
        .arg("-separator")
        .arg("\t")
        .arg(db)
        .arg(sql)
        .output()
        .map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).into_owned());
    }
    Ok(String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| l.split('\t').map(str::to_string).collect())
        .collect())
}

pub fn run(db: &Path, out: &Path, scope: &str) -> Result<(), String> {
    let filter = match scope {
        "whole" => "1",
        "uc" => "s.uc",
        _ => return Err("scope is whole or uc".into()),
    };
    // placements per schedule-driven class in scope
    let rows = q(
        db,
        &format!(
            "select p.class, count(*) from placements p join scope s on s.map = p.map
             join sdk_classes c on c.classname = p.class
             where c.spawn_init = 'MonsterInit' and {filter} group by p.class"
        ),
    )?;
    let place: BTreeMap<String, usize> = rows
        .iter()
        .map(|r| (r[0].clone(), r[1].parse().unwrap_or(0)))
        .collect();
    let need_rows = q(db, "select class, task from class_tasks")?;
    let status: BTreeMap<String, String> = q(
        db,
        "select task, status from port_tasks where ref = (select ref from today)",
    )?
    .into_iter()
    .map(|r| (r[0].clone(), r[1].clone()))
    .collect();
    for (mode, ok) in [
        ("strict", &["yes"][..]),
        ("lenient", &["yes", "partial"][..]),
    ] {
        let done: BTreeSet<String> = status
            .iter()
            .filter(|(_, s)| ok.contains(&s.as_str()))
            .map(|(t, _)| t.clone())
            .collect();
        let mut need: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for r in &need_rows {
            if place.contains_key(&r[0]) && !done.contains(&r[1]) {
                need.entry(r[0].clone()).or_default().insert(r[1].clone());
            }
        }
        for c in place.keys() {
            need.entry(c.clone()).or_default();
        }
        let mut bl = Table::new(
            "blockers",
            &["class", "placements", "missing_task_types", "missing"],
        );
        let mut v: Vec<_> = need.iter().collect();
        v.sort_by_key(|(c, m)| (m.len(), std::cmp::Reverse(place[*c]), (*c).clone()));
        for (c, m) in &v {
            row![bl; c, place[*c], m.len(), m.iter().cloned().collect::<Vec<_>>().join(";")];
        }
        let total: usize = place.values().sum();
        let mut runnable: usize = need
            .iter()
            .filter(|(_, m)| m.is_empty())
            .map(|(c, _)| place[c])
            .sum();
        let mut classes_ok = need.values().filter(|m| m.is_empty()).count();
        let mut gr = Table::new(
            "greedy",
            &[
                "step",
                "task",
                "classes_unlocked",
                "placements_unlocked",
                "cum_classes",
                "cum_placements",
                "cum_share",
                "port_status",
            ],
        );
        row![gr; 0, "(today)", classes_ok, runnable, classes_ok, runnable, format!("{:.3}", runnable as f64 / total.max(1) as f64), ""];
        let mut step = 0;
        loop {
            let open: BTreeSet<String> = need.values().flat_map(|m| m.iter().cloned()).collect();
            if open.is_empty() {
                break;
            }
            let mut best: Option<(usize, usize, String)> = None;
            for t in &open {
                let gain: usize = need
                    .iter()
                    .filter(|(_, m)| m.len() == 1 && m.contains(t))
                    .map(|(c, _)| place[c])
                    .sum();
                let wait: usize = need
                    .iter()
                    .filter(|(_, m)| m.contains(t))
                    .map(|(c, _)| place[c])
                    .sum();
                let key = (gain, wait, t.clone());
                if best.as_ref().is_none_or(|b| (key.0, key.1) > (b.0, b.1)) {
                    best = Some(key);
                }
            }
            let (_, _, t) = best.unwrap();
            let mut unl = Vec::new();
            for (c, m) in need.iter_mut() {
                if m.remove(&t) && m.is_empty() {
                    unl.push(c.clone());
                }
            }
            step += 1;
            let p: usize = unl.iter().map(|c| place[c]).sum();
            runnable += p;
            classes_ok += unl.len();
            row![gr; step, t, unl.join(";"), p, classes_ok, runnable, format!("{:.3}", runnable as f64 / total.max(1) as f64),
                status.get(&t).cloned().unwrap_or_else(|| "not in table".into())];
        }
        let dir = out.join(mode);
        bl.write(&dir)?;
        gr.write(&dir)?;
    }
    eprintln!(
        "measure {scope}: {} schedule-driven classes placed",
        place.len()
    );
    Ok(())
}
