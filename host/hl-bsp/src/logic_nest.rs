//! Cook-time list of the deepest map-logic chains each map can run on the stack
//! (shared/logic_nest.rs). hl-build prices every chain with the frames of each link and fails
//! the link when one would reach the guard its gates test.
//!
//! The walk over-approximates what the game does in one frame: every used entity fires its
//! targets at once unless it has a delay or is a multi_manager (both queue to a later pass at
//! depth 0); a used breakable breaks; a breakable that breaks fires its targets, may explode,
//! and may drop an item; a used env_explosion (one that deals damage) and an exploding breakable
//! set off a blast; a blast breaks every breakable it could reach with damage to spare, line of
//! sight ignored, and kills every func_guntarget on the map, which fires its targets (the
//! guntarget moves along its path, so where it is when the blast goes off is unknown); a
//! spawned monster touches every monster-touchable trigger around it (a dropped item touches
//! none). Each use, break and blast is one step. A chain may use an entity again (a relay loop,
//! stopped in the game by `trigger_rules::MAX_FIRE_DEPTH`), so the walk counts simple paths:
//! each entity used, broken and exploded at most once along a chain.
//!
//! A chain may also start at a blast that no map logic set off (a grenade, a satchel, a monster's
//! explosion): that blast may break any breakable or kill any guntarget.
//!
//! What the stack cost of a chain depends on is its first step and how many times each kind of
//! step opens each other kind (`EDGE_NAMES`): the per-edge costs add up. A map's report keeps the
//! Pareto-maximal count vectors of its chains, per first step: every other chain is no deeper
//! than one of them.

use hl_format::logic::*;

/// What the walk reads of one cooked logic record.
#[derive(Clone, Copy, Debug, Default)]
pub struct Node {
    pub kind: u8,
    pub spawnflags: u16,
    pub targetname: u16,
    pub target: u16,
    pub delay_ticks: u16,
    /// Breakable: explode magnitude (`speed`).
    pub speed: u16,
    /// Breakable: health. env_explosion: magnitude.
    pub arg0: u16,
    /// func_guntarget: the name it fires when killed (its `message`, as the game's
    /// `damage_brush_ent` reads it).
    pub arg1: u16,
    pub origin: [i32; 3],
    pub mins: [i32; 3],
    pub maxs: [i32; 3],
}

/// trigger_once / trigger_multiple spawnflag: monsters touch it.
const SF_TRIGGER_ALLMONSTERS: u16 = 1;
/// env_explosion spawnflag: no damage.
const SF_ENVEXPLOSION_NODAMAGE: u16 = 1;
/// How far around a spawn point a trigger counts as touched (a monster's hull).
const TOUCH_REACH: i32 = 64;
/// Node visits before the walk gives up and fails the cook.
const WALK_BUDGET: u64 = 20_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Use,
    Break,
    /// A blast's brush pass (the game's `radius_damage`).
    Blast,
}

impl Step {
    fn name(self) -> &'static str {
        match self {
            Step::Use => "use",
            Step::Break => "break",
            Step::Blast => "blast",
        }
    }
}

/// The edge names, as hl-build's stack_static reads them. A break opens a break only through a
/// blast, and a blast sets off another only through a break, so there is no `bb` or `ee`.
pub const EDGE_NAMES: [&str; 7] = ["uu", "ub", "ue", "bu", "be", "eu", "eb"];

/// The index in `EDGE_NAMES` of a step of kind `from` opening one of kind `to`.
fn edge(from: Step, to: Step) -> usize {
    match (from, to) {
        (Step::Use, Step::Use) => 0,
        (Step::Use, Step::Break) => 1,
        (Step::Use, Step::Blast) => 2,
        (Step::Break, Step::Use) => 3,
        (Step::Break, Step::Blast) => 4,
        (Step::Blast, Step::Use) => 5,
        (Step::Blast, Step::Break) => 6,
        (Step::Break, Step::Break) | (Step::Blast, Step::Blast) => {
            unreachable!("`next` opens no {from:?} step from a {to:?} step")
        }
    }
}

/// What a chain costs on the stack: its first step and how often each edge occurs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub first: Step,
    pub counts: [u32; 7],
}

impl Shape {
    /// Steps along the chain.
    pub fn steps(&self) -> u32 {
        1 + self.counts.iter().sum::<u32>()
    }

    /// Whether every chain of `other`'s shape is no deeper than one of this shape.
    fn covers(&self, other: &Shape) -> bool {
        self.first == other.first && (0..7).all(|i| self.counts[i] >= other.counts[i])
    }

    /// `<map> uu=<n> ub=<n> ue=<n> bu=<n> be=<n> eu=<n> eb=<n> first=<use|break|blast>`.
    pub fn report_line(&self, map: &str) -> String {
        let mut line = map.to_string();
        for (name, count) in EDGE_NAMES.iter().zip(self.counts) {
            line.push_str(&format!(" {name}={count}"));
        }
        line.push_str(&format!(" first={}", self.first.name()));
        line
    }
}

/// Add `shape` to a Pareto frontier unless a kept shape covers it; drop those it covers.
fn keep(frontier: &mut Vec<Shape>, shape: Shape) {
    if frontier.iter().any(|kept| kept.covers(&shape)) {
        return;
    }
    frontier.retain(|kept| !shape.covers(kept));
    frontier.push(shape);
}

/// What the walk found for one map.
#[derive(Debug, Default)]
pub struct Chains {
    /// The most steps one chain opens, and that chain's record indices.
    pub deepest: usize,
    pub chain: Vec<usize>,
    /// The Pareto-maximal chain shapes.
    pub shapes: Vec<Shape>,
}

fn center(n: &Node) -> [i32; 3] {
    [0, 1, 2].map(|i| (n.mins[i] + n.maxs[i]) / 2)
}

fn dist(a: [i32; 3], b: [i32; 3]) -> i64 {
    let d2: i64 = (0..3).map(|i| ((a[i] - b[i]) as i64).pow(2)).sum();
    (d2 as f64).sqrt() as i64
}

/// What a blast of `magnitude` at `pos` opens: the breakables it could break, and the targets of
/// every func_guntarget (`guntargets`). env_explosion moves its centre up to
/// (magnitude * 3 - 72) / 5 off the floor it finds within 40 units, so the reach is widened by
/// both; damage is the most RadiusDamage could deal at that slack (capped at 255).
fn blast(nodes: &[Node], pos: [i32; 3], magnitude: u16, out: &mut Vec<(usize, Step)>) {
    guntargets(nodes, out);
    let radius = magnitude as i64 * 5 / 2;
    let slack = ((magnitude as i64 * 3 - 72).max(0) / 5) + 40;
    let damage = magnitude.min(255) as i64;
    for (j, n) in nodes.iter().enumerate() {
        if n.kind != LOGIC_FUNC_BREAKABLE {
            continue;
        }
        let d = (dist(pos, center(n)) - slack).max(0);
        if d >= radius {
            continue;
        }
        if damage * (radius - d) / radius >= n.arg0.max(1) as i64 {
            out.push((j, Step::Break));
        }
    }
}

/// What killing a func_guntarget opens: `damage_brush_ent` fires its `message` (`arg1`). Any
/// guntarget counts: it rides a path, so the cook cannot tell where it is when a blast goes off,
/// and its health is not checked against the damage either.
fn guntargets(nodes: &[Node], out: &mut Vec<(usize, Step)>) {
    for gun in nodes
        .iter()
        .filter(|n| n.kind == LOGIC_FUNC_GUNTARGET && n.arg1 != 0)
    {
        for (j, n) in nodes.iter().enumerate() {
            if n.targetname == gun.arg1 {
                out.push((j, Step::Use));
            }
        }
    }
}

/// Monster-touchable triggers around `pos`.
fn touches(nodes: &[Node], pos: [i32; 3], out: &mut Vec<(usize, Step)>) {
    for (j, n) in nodes.iter().enumerate() {
        if (n.kind == LOGIC_TRIGGER_ONCE || n.kind == LOGIC_TRIGGER_MULTIPLE)
            && n.spawnflags & SF_TRIGGER_ALLMONSTERS != 0
            && (0..3)
                .all(|i| pos[i] + TOUCH_REACH >= n.mins[i] && pos[i] - TOUCH_REACH <= n.maxs[i])
        {
            out.push((j, Step::Use));
        }
    }
}

fn fires(nodes: &[Node], from: &Node, out: &mut Vec<(usize, Step)>) {
    if from.target == 0 || from.delay_ticks != 0 || from.kind == LOGIC_MULTI_MANAGER {
        return;
    }
    for (j, n) in nodes.iter().enumerate() {
        if n.targetname == from.target {
            out.push((j, Step::Use));
        }
    }
}

fn next(nodes: &[Node], i: usize, step: Step) -> Vec<(usize, Step)> {
    let n = &nodes[i];
    let mut out = Vec::new();
    match step {
        Step::Use => {
            if n.kind == LOGIC_FUNC_BREAKABLE {
                out.push((i, Step::Break));
            }
            fires(nodes, n, &mut out);
            if n.kind == LOGIC_ENV_EXPLOSION && n.spawnflags & SF_ENVEXPLOSION_NODAMAGE == 0 {
                out.push((i, Step::Blast));
            }
            if n.kind == LOGIC_MONSTERMAKER {
                touches(nodes, n.origin, &mut out);
            }
        }
        Step::Break => {
            fires(nodes, n, &mut out);
            if n.speed != 0 {
                out.push((i, Step::Blast));
            }
            // A dropped item touches no trigger: CBaseTrigger::MultiTouch (dlls/triggers.cpp)
            // reacts to clients, monsters and pushables only (the game's `prop_place_item`).
        }
        // Record `i` set the blast off: an env_explosion at its origin with its magnitude, or an
        // exploding breakable at its centre with its explode magnitude.
        Step::Blast => {
            if n.kind == LOGIC_ENV_EXPLOSION {
                blast(nodes, n.origin, n.arg0, &mut out);
            } else {
                blast(nodes, center(n), n.speed, &mut out);
            }
        }
    }
    out.retain(|&(j, s)| !(j == i && s == step));
    out
}

/// Every chain of `nodes`: the deepest by steps and the Pareto-maximal shapes. Fails only when
/// the walk runs over its budget.
pub fn chains(nodes: &[Node]) -> Result<Chains, String> {
    const STEPS: [Step; 3] = [Step::Use, Step::Break, Step::Blast];
    let edges: Vec<[Vec<(usize, Step)>; 3]> = (0..nodes.len())
        .map(|i| STEPS.map(|step| next(nodes, i, step)))
        .collect();
    struct Walk<'a> {
        edges: &'a [[Vec<(usize, Step)>; 3]],
        /// Per step kind: the records the chain already holds in that kind.
        held: [Vec<bool>; 3],
        path: Vec<usize>,
        first: Step,
        counts: [u32; 7],
        budget: u64,
        out: Chains,
    }
    impl Walk<'_> {
        /// Enter step `step` of record `i`; false when the chain already holds it.
        fn walk(&mut self, i: usize, step: Step) -> Result<bool, String> {
            self.budget = self
                .budget
                .checked_sub(1)
                .ok_or("logic nest walk over budget")?;
            if self.held[step as usize][i] {
                return Ok(false);
            }
            self.held[step as usize][i] = true;
            self.path.push(i);
            if self.path.len() > self.out.deepest {
                self.out.deepest = self.path.len();
                self.out.chain = self.path.clone();
            }
            let extended = self.walk_on(i, step)?;
            // A chain that goes no further: any shorter one is covered by it.
            if !extended {
                self.end_chain();
            }
            self.path.pop();
            self.held[step as usize][i] = false;
            Ok(true)
        }

        /// Walk every step that step `step` of record `i` opens; true when one opened.
        fn walk_on(&mut self, i: usize, step: Step) -> Result<bool, String> {
            let mut extended = false;
            for k in 0..self.edges[i][step as usize].len() {
                let (j, s) = self.edges[i][step as usize][k];
                extended |= self.walk_edge(step, j, s)?;
            }
            Ok(extended)
        }

        /// Walk step `to` of record `j`, opened by a step of kind `from`.
        fn walk_edge(&mut self, from: Step, j: usize, to: Step) -> Result<bool, String> {
            let e = edge(from, to);
            self.counts[e] += 1;
            let opened = self.walk(j, to);
            self.counts[e] -= 1;
            opened
        }

        fn end_chain(&mut self) {
            keep(
                &mut self.out.shapes,
                Shape {
                    first: self.first,
                    counts: self.counts,
                },
            );
        }
    }
    let mut walk = Walk {
        edges: &edges,
        held: [
            vec![false; nodes.len()],
            vec![false; nodes.len()],
            vec![false; nodes.len()],
        ],
        path: Vec::new(),
        first: Step::Use,
        counts: [0; 7],
        budget: WALK_BUDGET,
        out: Chains::default(),
    };
    for i in 0..nodes.len() {
        for step in [Step::Use, Step::Break] {
            if step == Step::Break && nodes[i].kind != LOGIC_FUNC_BREAKABLE {
                continue;
            }
            // Nothing uses a breakable without a name: a fire reaches only named entities, and
            // the player's use takes buttons, chargers and use-only doors (CBreakable has no use
            // caps, dlls/func_break.h). Its chains start with its break.
            if step == Step::Use
                && nodes[i].kind == LOGIC_FUNC_BREAKABLE
                && nodes[i].targetname == 0
            {
                continue;
            }
            walk.first = step;
            walk.walk(i, step)?;
        }
    }
    // A blast no map logic set off (a grenade, a satchel, a monster's): it is no record, so the
    // chain starts at it with no entity held, and it may open anything a blast can. A record's
    // own blasts (env_explosion, exploding breakable) start from their use or break above.
    walk.first = Step::Blast;
    let mut opens = Vec::new();
    for (j, n) in nodes.iter().enumerate() {
        if n.kind == LOGIC_FUNC_BREAKABLE {
            opens.push((j, Step::Break));
        }
    }
    guntargets(nodes, &mut opens);
    for (j, to) in opens {
        walk.walk_edge(Step::Blast, j, to)?;
    }
    Ok(walk.out)
}

/// The chains of `nodes`, with the shapes appended to the report file `LOGIC_CHAIN_REPORT`
/// names (one line per shape, under `map`) when it is set. A line the file already holds is not
/// appended again: a map whose rooms are cooked a second time (`cook`'s corner-read retry)
/// collects its logic twice.
pub fn report(nodes: &[Node], map: &str) -> Result<Chains, String> {
    let path = std::env::var_os("LOGIC_CHAIN_REPORT");
    report_to(nodes, map, path.as_deref().map(std::path::Path::new))
}

fn report_to(nodes: &[Node], map: &str, path: Option<&std::path::Path>) -> Result<Chains, String> {
    let found = chains(nodes)?;
    if let Some(path) = path {
        use std::io::Write as _;
        let held = std::fs::read_to_string(path).unwrap_or_default();
        let held: std::collections::HashSet<&str> = held.lines().collect();
        let mut text = String::new();
        for shape in &found.shapes {
            let line = shape.report_line(map);
            if !held.contains(line.as_str()) {
                text.push_str(&line);
                text.push('\n');
            }
        }
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .map_err(|error| format!("append {}: {error}", path.display()))?;
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relay(name: u16, target: u16) -> Node {
        Node {
            kind: LOGIC_TRIGGER_RELAY,
            targetname: name,
            target,
            ..Node::default()
        }
    }

    fn deepest(nodes: &[Node]) -> usize {
        chains(nodes).unwrap().deepest
    }

    /// A shape from its first step and its nonzero edges by name.
    fn shape(first: Step, edges: &[(&str, u32)]) -> Shape {
        let mut counts = [0; 7];
        for &(name, count) in edges {
            counts[EDGE_NAMES.iter().position(|e| *e == name).unwrap()] = count;
        }
        Shape { first, counts }
    }

    fn no_shape_covers_another(shapes: &[Shape]) {
        for (a, x) in shapes.iter().enumerate() {
            for (b, y) in shapes.iter().enumerate() {
                assert!(a == b || !x.covers(y), "{x:?} covers {y:?}");
            }
        }
    }

    #[test]
    fn a_relay_chain_counts_each_use() {
        let nodes = [relay(5, 1), relay(1, 2), relay(2, 3), relay(3, 0)];
        assert_eq!(deepest(&nodes), 4);
        let found = chains(&nodes).unwrap();
        // Every chain is a run of uses; the longest covers the rest.
        assert_eq!(found.shapes, vec![shape(Step::Use, &[("uu", 3)])]);
        assert_eq!(found.shapes[0].steps(), 4);
        assert_eq!(
            found.shapes[0].report_line("c1a0"),
            "c1a0 uu=3 ub=0 ue=0 bu=0 be=0 eu=0 eb=0 first=use"
        );
    }

    #[test]
    fn a_loop_is_walked_once() {
        let nodes = [relay(1, 2), relay(2, 1)];
        assert_eq!(deepest(&nodes), 2);
    }

    #[test]
    fn delays_and_multi_managers_end_a_chain() {
        let mut slow = relay(1, 2);
        slow.delay_ticks = 4;
        let mut mm = relay(3, 4);
        mm.kind = LOGIC_MULTI_MANAGER;
        let nodes = [relay(5, 1), slow, relay(2, 0), relay(6, 3), mm, relay(4, 0)];
        assert_eq!(deepest(&nodes), 2);
    }

    /// A crate 32 units wide at `x`, exploding with 75: its blast reaches the next two crates
    /// 100 units apart.
    fn crate_at(x: i32) -> Node {
        Node {
            kind: LOGIC_FUNC_BREAKABLE,
            speed: 75,
            arg0: 20,
            mins: [x - 16, 0, -16],
            maxs: [x + 16, 32, 16],
            ..Node::default()
        }
    }

    #[test]
    fn an_exploding_crate_domino_steps_through_each_blast() {
        // Nameless, nothing can use them: a chain starts with a break, or with a blast no map
        // logic set off. Each crate breaks, then blasts: three breaks, three blasts.
        let nameless = [crate_at(0), crate_at(100), crate_at(200)];
        let found = chains(&nameless).unwrap();
        assert_eq!(found.deepest, 6);
        assert!(
            found.shapes.iter().all(|s| s.first != Step::Use),
            "{:?}",
            found.shapes
        );
        assert!(found
            .shapes
            .contains(&shape(Step::Break, &[("be", 3), ("eb", 2)])));
        // A grenade's blast breaks the first, then the domino runs as above.
        assert!(found
            .shapes
            .contains(&shape(Step::Blast, &[("be", 3), ("eb", 3)])));
        no_shape_covers_another(&found.shapes);
        // Named, the first can be used: it breaks, and the domino follows.
        let mut named = crate_at(0);
        named.targetname = 7;
        let found = chains(&[named, crate_at(100), crate_at(200)]).unwrap();
        assert_eq!(found.deepest, 7);
        assert!(found
            .shapes
            .contains(&shape(Step::Use, &[("ub", 1), ("be", 3), ("eb", 2)])));
        assert!(found
            .shapes
            .contains(&shape(Step::Break, &[("be", 3), ("eb", 2)])));
        no_shape_covers_another(&found.shapes);
    }

    #[test]
    fn a_guntarget_killed_by_a_blast_fires_its_targets() {
        // An env_explosion (named 9) far from a guntarget that fires 5 when killed; relay 5 fires
        // relay 6. The guntarget rides a path, so distance does not matter.
        let explosion = Node {
            kind: LOGIC_ENV_EXPLOSION,
            targetname: 9,
            arg0: 100,
            origin: [5000, 0, 0],
            ..Node::default()
        };
        let gun = Node {
            kind: LOGIC_FUNC_GUNTARGET,
            arg1: 5,
            mins: [-16, -16, -16],
            maxs: [16, 16, 16],
            ..Node::default()
        };
        let nodes = [explosion, gun, relay(5, 6), relay(6, 0)];
        let found = chains(&nodes).unwrap();
        assert!(found
            .shapes
            .contains(&shape(Step::Use, &[("ue", 1), ("eu", 1), ("uu", 1)])));
        assert!(found
            .shapes
            .contains(&shape(Step::Blast, &[("eu", 1), ("uu", 1)])));
        // A no-damage explosion sets off no blast.
        let mut quiet = explosion;
        quiet.spawnflags = SF_ENVEXPLOSION_NODAMAGE;
        let found = chains(&[quiet, gun, relay(5, 6), relay(6, 0)]).unwrap();
        assert!(found
            .shapes
            .iter()
            .all(|s| s.first == Step::Blast || s.counts[edge(Step::Use, Step::Blast)] == 0));
    }

    #[test]
    fn a_kept_shape_drops_the_ones_it_covers() {
        let mut frontier = Vec::new();
        keep(&mut frontier, shape(Step::Use, &[("uu", 1)]));
        keep(&mut frontier, shape(Step::Use, &[("ub", 1)]));
        keep(&mut frontier, shape(Step::Use, &[]));
        assert_eq!(frontier.len(), 2);
        keep(&mut frontier, shape(Step::Use, &[("uu", 1), ("ub", 1)]));
        assert_eq!(frontier, vec![shape(Step::Use, &[("uu", 1), ("ub", 1)])]);
        keep(&mut frontier, shape(Step::Break, &[]));
        assert_eq!(frontier.len(), 2);
    }

    #[test]
    fn a_report_line_is_written_once_per_map() {
        let dir = std::env::temp_dir().join(format!("logic-nest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chains.txt");
        std::fs::write(&path, "").unwrap();
        // Other entity tests call report concurrently. Keep the path local.
        let nodes = [relay(5, 1), relay(1, 0)];
        for map in ["c1a0", "c1a0", "c1a1"] {
            report_to(&nodes, map, Some(&path)).unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(text.lines().count(), 2, "{text}");
    }

    #[test]
    fn the_walk_budget_still_fails_the_cook() {
        // Every relay fires every other: the simple paths explode past the budget.
        let nodes: Vec<Node> = (0..12).map(|_| relay(1, 1)).collect();
        assert!(chains(&nodes).unwrap_err().contains("budget"));
    }
}
