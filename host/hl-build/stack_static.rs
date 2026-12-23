//! Static worst-case stack depth of the shipped game, from its ELF.
//!
//! The emulator watermark (stack_gate.rs) only sees the paths a scenario walks.
//! The deepest stack the game can reach is set by its recursive functions: the
//! BSP clip-hull traces recurse once per plane they straddle, 136 B a level,
//! down trees 84 levels deep on the campaign's worst map. This reads
//! `llvm-objdump -d` of the link (every `addiu $sp, $sp, -N` is a frame, every
//! `jal`/`j` an edge), collapses cycles with Tarjan's algorithm, and bounds each
//! cycle by its frame times the depth of the data it walks.
//!
//! Map logic is the one cycle no data bounds: a chain of uses, breaks and blasts runs depth first
//! on the stack (shared/logic_nest.rs). Its gates open a step only above a floor, so the logic
//! group is priced from a guard depth `G` that this analysis picks to put the deepest path exactly
//! at the limit the stack reserve allows; hl-build writes the floor into the image.
//!
//! Indirect calls (`jalr`) are not edges; the build has three, none recursive.

use std::collections::{BTreeMap, HashMap};

/// Depths the recursion bounds use, measured from the retail BSPs the campaign
/// ships (`clipnodes` of hulls 1..3 and `nodes` of hull 0, over the 103 maps).
/// Raise them when a map is recooked deeper.
#[derive(Clone, Copy, Debug)]
pub struct Depths {
    /// Deepest clip tree (c2a4a, hull 1: 84 levels), plus the root frame.
    pub clip_frames: u32,
    /// Deepest hull-0 node tree (c2a4a: 63 levels), plus two.
    pub hull0_frames: u32,
}

pub const CAMPAIGN_DEPTHS: Depths = Depths {
    clip_frames: 85,
    hull0_frames: 65,
};

#[path = "../../shared/logic_nest.rs"]
pub mod logic_nest;

use logic_nest::{LOGIC_BLAST_NODE, LOGIC_NEST_GATES};

/// `SOFT_SPLIT_MAX_DEPTH` (6) plus the root.
const SOFT_CELL_FRAMES: u32 = 7;
/// Most levels `emit_residue_children` is asked for (call sites pass 1 to 3).
const RESIDUE_FRAMES: u32 = 4;
/// `push_model_tri` splits an oversized triangle until `depth >= 4`: levels 0 to 4.
const MODEL_TRI_FRAMES: u32 = 5;
/// `core::str::slice_error_fail`'s panic path re-entering itself through the message's own
/// slicing: the first failure and one more.
const STR_SLICE_PANIC_FRAMES: u32 = 2;

/// The kinds of node a chain is priced through: the two gates as `LOGIC_NEST_GATES` lists them,
/// then the blast (`LOGIC_BLAST_NODE`).
pub const STEP_NAMES: [&str; 3] = ["use", "break", "blast"];
/// The blast's index in `STEP_NAMES`.
const BLAST: usize = 2;
/// The edges a chain can take between consecutive nodes, as the cook's chain report names them
/// (`uu` a use opening a use, `ue` a use setting off a blast, `eb` a blast breaking a breakable,
/// and so on), with their (from, to) kinds. A break opens a break only through a blast, and a
/// blast sets off another only through a break, so `bb` and `ee` are not chain edges; `Logic`
/// still prices them so a code path the cook does not model shows in the summary.
pub const EDGE_NAMES: [&str; 7] = ["uu", "ub", "ue", "bu", "be", "eu", "eb"];
pub const EDGES: [(usize, usize); 7] = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)];

/// The deepest stack `main` may reach for a stack reserve of `reserve` bytes: the reserve
/// keeps a quarter over the bound plus the 48 B above `main`'s entry
/// (`(bound + 48) * 1.25 <= reserve`, stack_gate.rs).
pub fn limit_for(reserve: u32) -> u32 {
    (reserve * 4 / 5).saturating_sub(48)
}

#[derive(Debug)]
pub struct Analysis {
    /// Bytes of stack below `main`'s entry, worst case.
    pub worst: u32,
    /// What sets it.
    pub limiter: String,
    /// One line per recursive function group: its bound.
    pub recursion: Vec<(u32, String)>,
    /// The deepest plain call chains, by the function they end in.
    pub chains: Vec<(u32, String)>,
    /// The map-logic group and its guard, when the image has one.
    pub logic: Option<Logic>,
}

/// The map-logic group (the call-graph cycle through `LOGIC_NEST_GATES`), priced against a
/// limit. Every depth is in bytes below `main`'s entry SP.
///
/// A gate opens its step only while the address of a local inside its own frame is at or above
/// the floor (`main`'s entry SP minus `guard`), so an open step entered at most `guard` deep,
/// and everything until the next gate's frame (dropped or not) adds at most `step`.
#[derive(Clone, Debug)]
pub struct Logic {
    /// `G`: the deepest a step may open.
    pub guard: u32,
    /// The most one step adds: a gate's frame plus the longest gate-free path through the group
    /// to (and including) the next gate's frame, or to where the path stops.
    pub step: u32,
    /// The most everything the group calls adds under it (`below` of the group).
    pub below: u32,
    /// The limit the analysis ran with.
    pub limit: u32,
    /// The group's entry: the deepest a caller outside it calls in.
    pub entry: u32,
    /// The deepest a path in from outside reaches before any step opens, the first gate's
    /// frame included.
    pub prefix: u32,
    /// Per node kind (`STEP_NAMES`): the deepest a first node of that kind is entered (no other
    /// node before it). A chain starts at a blast when a grenade, a monster or a probe sets one
    /// off outside map logic.
    pub first: [Option<u32>; 3],
    /// Per (from, to) node kind: how much deeper the next node is entered than the one that
    /// opens it (the opener's frame plus the longest path to the next node that passes no other
    /// node; the next node's frame is not counted). `None` when the code has no such path.
    pub edge: [[Option<u32>; 3]; 3],
    /// Per step kind: the largest frame of a gate of that kind.
    pub gate_frame: [u32; 2],
}

/// One line of the cook's chain report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainShape {
    pub map: String,
    /// Kind of the first node (index into `STEP_NAMES`).
    pub first: usize,
    /// How many times each edge (`EDGE_NAMES`) occurs along the chain.
    pub counts: [u32; 7],
}

impl ChainShape {
    /// `<map> uu=<n> ub=<n> ue=<n> bu=<n> be=<n> eu=<n> eb=<n> first=<use|break|blast>`.
    pub fn parse(line: &str) -> Result<ChainShape, String> {
        let mut words = line.split_whitespace();
        let map = words.next().ok_or("empty chain line")?.to_string();
        let mut counts = [None; 7];
        let mut first = None;
        for word in words {
            let (key, value) = word
                .split_once('=')
                .ok_or_else(|| format!("chain line `{line}`: `{word}` is not key=value"))?;
            if let Some(i) = EDGE_NAMES.iter().position(|edge| *edge == key) {
                counts[i] = Some(
                    value
                        .parse::<u32>()
                        .map_err(|error| format!("chain line `{line}`: {key}: {error}"))?,
                );
            } else if key == "first" {
                first = STEP_NAMES.iter().position(|step| *step == value);
            } else {
                return Err(format!("chain line `{line}`: unknown key `{key}`"));
            }
        }
        let first =
            first.ok_or_else(|| format!("chain line `{line}`: no first=use|break|blast"))?;
        let mut out = [0; 7];
        for (i, count) in counts.iter().enumerate() {
            out[i] = count.ok_or_else(|| format!("chain line `{line}`: no {}=", EDGE_NAMES[i]))?;
        }
        Ok(ChainShape {
            map,
            first,
            counts: out,
        })
    }
}

impl Logic {
    /// The deepest the last step of `chain` is entered.
    pub fn last_step_entry(&self, chain: &ChainShape) -> Result<u32, String> {
        let mut depth = self.first[chain.first].ok_or_else(|| {
            format!(
                "{}: a chain starts with a {} step, and no call path into the logic group reaches \
                 that node",
                chain.map, STEP_NAMES[chain.first]
            )
        })?;
        for (i, &count) in chain.counts.iter().enumerate() {
            if count == 0 {
                continue;
            }
            let (from, to) = EDGES[i];
            let cost = self.edge[from][to].ok_or_else(|| {
                format!(
                    "{}: the chain has {count} {} edge(s), and the code has no path for it that \
                     passes no other node, so its stack cannot be priced",
                    chain.map, EDGE_NAMES[i]
                )
            })?;
            depth = depth.saturating_add(count.saturating_mul(cost));
        }
        Ok(depth)
    }

    /// How far the deepest step of `chain` stays from the guard: the step's entry plus the largest
    /// gate frame (the local the gate tests may sit at the bottom of its frame) must not pass
    /// `guard`, or the step could be dropped. Negative: the chain would drop a step. A chain that
    /// ends on a blast (it breaks nothing and kills no guntarget) is checked as if a gate opened
    /// at the blast's entry: nothing is dropped there, so this only errs on the safe side.
    pub fn margin(&self, chain: &ChainShape) -> Result<i64, String> {
        let deepest = self.last_step_entry(chain)? as i64
            + self.gate_frame.iter().copied().max().unwrap_or(0) as i64;
        Ok(self.guard as i64 - deepest)
    }

    /// The cook's chains, checked: the worst map and its margin, or an error naming the first
    /// chain that would drop a step.
    pub fn check_chains(&self, report: &str) -> Result<Option<(String, i64)>, String> {
        let mut worst: Option<(String, i64)> = None;
        for line in report.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let chain = ChainShape::parse(line)?;
            let margin = self.margin(&chain)?;
            if margin < 0 {
                return Err(format!(
                    "map {} has a logic chain ({line}) whose deepest step would open {} B past the \
                     guard G={} (step entry {} + gate frame): it would be dropped",
                    chain.map,
                    -margin,
                    self.guard,
                    self.last_step_entry(&chain)?
                ));
            }
            if worst.as_ref().is_none_or(|(_, m)| margin < *m) {
                worst = Some((chain.map.clone(), margin));
            }
        }
        Ok(worst)
    }

    /// One line for the build log. `bb` and `ee` follow the chain edges: a cost there is a code
    /// path the cook's walk does not model.
    pub fn summary(&self) -> String {
        // Edge names spell a blast `e`: `b` is taken by the break.
        let letter = |k: usize| ["u", "b", "e"][k];
        let edges: Vec<String> = EDGES
            .iter()
            .chain(&[(1, 1), (2, 2)])
            .map(|&(from, to)| {
                let name = format!("{}{}", letter(from), letter(to));
                match self.edge[from][to] {
                    Some(cost) => format!("{name}={cost}"),
                    None => format!("{name}=none"),
                }
            })
            .collect();
        let first: Vec<String> = (0..3)
            .map(|k| match self.first[k] {
                Some(depth) => format!("{}={depth}", STEP_NAMES[k]),
                None => format!("{}=none", STEP_NAMES[k]),
            })
            .collect();
        format!(
            "G={} step={} below={} limit={} entry={} prefix={} first[{}] edges[{}] \
             gate frames[use={} break={}]",
            self.guard,
            self.step,
            self.below,
            self.limit,
            self.entry,
            self.prefix,
            first.join(" "),
            edges.join(" "),
            self.gate_frame[0],
            self.gate_frame[1]
        )
    }
}

struct Func {
    name: String,
    frame: u32,
    calls: Vec<u32>,
}

fn parse(text: &str) -> BTreeMap<u32, Func> {
    let mut funcs: BTreeMap<u32, Func> = BTreeMap::new();
    let mut current = None;
    for line in text.lines() {
        if line.ends_with(">:") && !line.starts_with(' ') {
            if let Some((addr, rest)) = line.split_once(' ') {
                if let Ok(addr) = u32::from_str_radix(addr, 16) {
                    funcs.insert(
                        addr,
                        Func {
                            name: rest
                                .trim_start_matches('<')
                                .trim_end_matches(">:")
                                .to_string(),
                            frame: 0,
                            calls: Vec::new(),
                        },
                    );
                    current = Some(addr);
                    continue;
                }
            }
        }
        let Some(current) = current else { continue };
        let Some((addr, rest)) = line.trim_start().split_once(':') else {
            continue;
        };
        if u32::from_str_radix(addr, 16).is_err() {
            continue;
        }
        let instruction = rest.trim();
        let func = funcs.get_mut(&current).expect("current function exists");
        let mut words = instruction.split_whitespace();
        match words.next() {
            Some("addiu") => {
                let operands = words.collect::<Vec<_>>().join(" ");
                if let Some(amount) = operands.strip_prefix("$sp, $sp, -") {
                    let amount = amount.split_whitespace().next().unwrap_or("0");
                    let value = match amount.strip_prefix("0x") {
                        Some(hex) => u32::from_str_radix(hex, 16).unwrap_or(0),
                        None => amount.parse().unwrap_or(0),
                    };
                    func.frame = func.frame.max(value);
                }
            }
            Some(kind @ ("jal" | "j")) => {
                if let Some(target) = words
                    .next()
                    .and_then(|operand| operand.strip_prefix("0x"))
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                {
                    // objdump prints the 26-bit jump target without the segment.
                    let target = if target < 0x8000_0000 {
                        target | 0x8000_0000
                    } else {
                        target
                    };
                    func.calls
                        .push(if kind == "j" { target | 1 } else { target });
                }
            }
            _ => {}
        }
    }
    funcs
}

/// Worst-case stack below `root`'s entry, and the map-logic guard that keeps it within `limit`
/// (see `limit_for`). `zero_frame` names functions whose frame is not counted (none, now that
/// the menu's 16 KiB font packing runs where the arena is idle; kept for what-if runs).
///
/// Fails, naming what limits it, when a recursion has no known depth, a cycle of the logic group
/// passes no gate, the guard would leave no room for a first step, or anything outside the
/// logic group already reaches past `limit`.
pub fn analyse(
    text: &str,
    root: &str,
    depths: Depths,
    zero_frame: &[&str],
    limit: u32,
) -> Result<Analysis, String> {
    let funcs = parse(text);
    let starts: Vec<u32> = funcs.keys().copied().collect();
    let index: HashMap<u32, usize> = starts.iter().enumerate().map(|(i, a)| (*a, i)).collect();
    let owner = |addr: u32| match starts.binary_search(&addr) {
        Ok(i) => starts[i],
        Err(i) => starts[i.saturating_sub(1)],
    };
    let n = starts.len();
    let name = |v: usize| funcs[&starts[v]].name.as_str();
    let mut frame: Vec<u32> = starts.iter().map(|a| funcs[a].frame).collect();
    for (i, a) in starts.iter().enumerate() {
        if zero_frame.iter().any(|z| funcs[a].name.contains(z)) {
            frame[i] = 0;
        }
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, a) in starts.iter().enumerate() {
        for &call in &funcs[a].calls {
            let tail = call & 1 == 1;
            let target = call & !1;
            let o = owner(target);
            if target != o || (tail && o == *a) {
                continue;
            }
            adj[i].push(index[&o]);
        }
        adj[i].sort_unstable();
        adj[i].dedup();
    }

    // Tarjan, iterative.
    let mut order_index = vec![usize::MAX; n];
    let mut low = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut stack = Vec::new();
    let mut comp = vec![usize::MAX; n];
    let mut ncomp = 0;
    let mut counter = 0;
    for start in 0..n {
        if order_index[start] != usize::MAX {
            continue;
        }
        let mut work = vec![(start, 0usize)];
        order_index[start] = counter;
        low[start] = counter;
        counter += 1;
        stack.push(start);
        on_stack[start] = true;
        while let Some(&(v, edge)) = work.last() {
            if edge < adj[v].len() {
                work.last_mut().expect("work is non-empty").1 += 1;
                let w = adj[v][edge];
                if order_index[w] == usize::MAX {
                    order_index[w] = counter;
                    low[w] = counter;
                    counter += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    work.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(order_index[w]);
                }
            } else {
                work.pop();
                if let Some(&(parent, _)) = work.last() {
                    low[parent] = low[parent].min(low[v]);
                }
                if low[v] == order_index[v] {
                    loop {
                        let w = stack.pop().expect("component member");
                        on_stack[w] = false;
                        comp[w] = ncomp;
                        if w == v {
                            break;
                        }
                    }
                    ncomp += 1;
                }
            }
        }
    }
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); ncomp];
    for v in 0..n {
        members[comp[v]].push(v);
    }
    let component_frame: Vec<u32> = members
        .iter()
        .map(|m| m.iter().map(|&v| frame[v]).max().unwrap_or(0))
        .collect();
    let mut cadj: Vec<Vec<usize>> = vec![Vec::new(); ncomp];
    for v in 0..n {
        for &w in &adj[v] {
            if comp[v] != comp[w] {
                cadj[comp[v]].push(comp[w]);
            }
        }
    }
    for list in &mut cadj {
        list.sort_unstable();
        list.dedup();
    }

    // Which step a function opens, if it is a gate. v0 mangling prefixes each identifier with
    // its length, so a match cannot be a prefix of a longer name; generic instances and LLVM's
    // clones carry more after it.
    let kind: Vec<Option<usize>> = (0..n)
        .map(|v| {
            LOGIC_NEST_GATES
                .iter()
                .position(|gate| name(v).contains(gate))
        })
        .collect();
    let mut gate_comps: Vec<usize> = (0..n)
        .filter(|&v| kind[v].is_some())
        .map(|v| comp[v])
        .collect();
    gate_comps.sort_unstable();
    gate_comps.dedup();
    if gate_comps.len() > 1 {
        let names: Vec<String> = (0..n)
            .filter(|&v| kind[v].is_some())
            .map(|v| short(name(v)))
            .collect();
        return Err(format!(
            "the logic gates ({}) sit in {} separate call groups; the guard model expects one",
            names.join(", "),
            gate_comps.len()
        ));
    }
    let logic_comp = gate_comps.first().copied();
    // The nodes chains are priced through: the gates, and the blast node when the link has it
    // (`kind` of a gate, `BLAST` for the blast). A link without it prices blast edges as none.
    let node: Vec<Option<usize>> = (0..n)
        .map(|v| kind[v].or(name(v).contains(LOGIC_BLAST_NODE).then_some(BLAST)))
        .collect();

    // Each component's own bound: one frame for a plain function, its frame times the depth of
    // the data it walks for a recursive group. The logic group's is set below, from its entry.
    // A caller sits under the whole of it, and so does anything it calls: a recursion reached
    // from inside another one stacks on top of it.
    let cyclic: Vec<bool> = (0..ncomp)
        .map(|c| members[c].len() > 1 || adj[members[c][0]].contains(&members[c][0]))
        .collect();
    let mut recur = vec![0u32; ncomp];
    let mut label = vec!["call chain"; ncomp];
    for c in 0..ncomp {
        let has = |ident: &str| members[c].iter().any(|&v| name(v).contains(ident));
        (recur[c], label[c]) = if Some(c) == logic_comp {
            (0, "logic chain")
        } else if !cyclic[c] {
            (component_frame[c], "call chain")
        } else if has("4phys7recurse")
            || has("4phys18recurse_node_trace")
            || has("4phys13recurse_clear")
        {
            (
                component_frame[c] * depths.clip_frames,
                "clip-hull trace recursion",
            )
        } else if has("4phys20recurse_visual_clear")
            || has("4phys24visual_sphere_solid_from")
            || has("4phys14sound_contents")
            || has("20box_touches_pvs_node")
        {
            (
                component_frame[c] * depths.hull0_frames,
                "hull-0 node recursion",
            )
        } else if has("14emit_soft_cell") {
            (component_frame[c] * SOFT_CELL_FRAMES, "soft-cell split")
        } else if has("21emit_residue_children") {
            (component_frame[c] * RESIDUE_FRAMES, "residue split")
        } else if has("14push_model_tri") {
            (
                component_frame[c] * MODEL_TRI_FRAMES,
                "model triangle split",
            )
        } else if has("3str16slice_error_fail") {
            // core's str slicing panic (telemetry builds format with it): the message slices
            // its string at char boundaries it has already found, so it fails at most once more.
            (
                component_frame[c] * STR_SLICE_PANIC_FRAMES,
                "str slice panic",
            )
        } else {
            // A recursion nothing here bounds: no sound bound exists.
            let names: Vec<String> = members[c].iter().map(|&v| short(name(v))).collect();
            return Err(format!(
                "a recursion with no known depth bound: {} (add its depth to stack_static.rs)",
                names.join(", ")
            ));
        };
    }
    let root_addr = funcs
        .iter()
        .find(|(_, f)| f.name == root)
        .map(|(a, _)| *a)
        .ok_or_else(|| format!("`{root}` is not in the disassembly"))?;
    let root_comp = comp[index[&root_addr]];

    // Reverse topological order of everything reachable from the root.
    fn visit(c: usize, cadj: &[Vec<usize>], seen: &mut [bool], post: &mut Vec<usize>) {
        if seen[c] {
            return;
        }
        seen[c] = true;
        for &d in &cadj[c] {
            visit(d, cadj, seen, post);
        }
        post.push(c);
    }
    let mut seen = vec![false; ncomp];
    let mut post = Vec::new();
    visit(root_comp, &cadj, &mut seen, &mut post);
    let topo: Vec<usize> = post.iter().rev().copied().collect();

    let below_of = |recur: &[u32]| {
        let mut below = vec![0u32; ncomp];
        for &c in post.iter() {
            below[c] = cadj[c]
                .iter()
                .map(|&d| recur[d] + below[d])
                .max()
                .unwrap_or(0);
        }
        below
    };
    // The logic group calls nothing that calls back into it, so its own `below` is final here.
    let mut below = below_of(&recur);

    let mut entry = vec![i64::MIN; ncomp];
    entry[root_comp] = 0;
    let mut logic = None;
    for &c in &topo {
        if entry[c] == i64::MIN {
            continue;
        }
        if Some(c) == logic_comp {
            let model = logic_model(
                &members[c],
                &adj,
                &comp,
                c,
                &frame,
                &kind,
                &node,
                entry[c] as u32,
                below[c],
                limit,
                &name,
            )?;
            // Everything the group calls sits under its deepest point: an open step's span
            // under the guard, or the path in before any step opens.
            recur[c] = (model.guard + model.step).max(model.prefix) - model.entry;
            logic = Some(model);
        }
        for &d in &cadj[c] {
            entry[d] = entry[d].max(entry[c] + i64::from(recur[c]));
        }
    }
    below = below_of(&recur);

    let mut worst = (0u32, String::new());
    let mut recursion = Vec::new();
    let mut chains = Vec::new();
    for c in 0..ncomp {
        if entry[c] == i64::MIN {
            continue;
        }
        let first = short(name(members[c][0]));
        let (recur, label, cyclic) = (recur[c], label[c], cyclic[c]);
        let total = entry[c] as u32 + recur + below[c];
        if cyclic || Some(c) == logic_comp {
            recursion.push((
                total,
                format!(
                    "{label}: {first} (above {} + recursion {recur} + below {})",
                    entry[c], below[c]
                ),
            ));
        } else if below[c] == 0 {
            chains.push((total, format!("{first} ({} B frame)", component_frame[c])));
        }
        // On a tie the logic group names the limit: its guard is what put it there.
        if total > worst.0 || (total == worst.0 && Some(c) == logic_comp) {
            worst = (total, format!("{label}: {first}"));
        }
    }
    recursion.sort_by(|a, b| b.0.cmp(&a.0));
    chains.sort_by(|a, b| b.0.cmp(&a.0));
    if worst.0 > limit {
        return Err(format!(
            "the stack bound {} B passes the limit {limit} B (stack reserve * 4/5 - 48) without \
             any map logic nesting: {}",
            worst.0, worst.1
        ));
    }
    Ok(Analysis {
        worst: worst.0,
        limiter: worst.1,
        recursion,
        chains,
        logic,
    })
}

/// Price the logic group `c` (see `Logic`), entered `entry` deep with `below` under it, and pick
/// the guard that puts its deepest path exactly at `limit`.
#[allow(clippy::too_many_arguments)]
fn logic_model<'a>(
    members: &[usize],
    adj: &[Vec<usize>],
    comp: &[usize],
    c: usize,
    frame: &[u32],
    kind: &[Option<usize>],
    node: &[Option<usize>],
    entry: u32,
    below: u32,
    limit: u32,
    name: &dyn Fn(usize) -> &'a str,
) -> Result<Logic, String> {
    let inside = |v: usize| adj[v].iter().copied().filter(move |&w| comp[w] == c);
    let gate = |v: usize| kind[v].is_some();

    // The gate-free part of the group must be acyclic: a cycle that passes no gate opens no step,
    // so nothing bounds it.
    {
        let mut colour = HashMap::new(); // 1 open, 2 done
        fn dfs(
            v: usize,
            colour: &mut HashMap<usize, u8>,
            next: &dyn Fn(usize) -> Vec<usize>,
            path: &mut Vec<usize>,
        ) -> Option<Vec<usize>> {
            colour.insert(v, 1);
            path.push(v);
            for w in next(v) {
                match colour.get(&w) {
                    Some(1) => {
                        let at = path.iter().position(|&p| p == w).unwrap_or(0);
                        return Some(path[at..].to_vec());
                    }
                    Some(_) => {}
                    None => {
                        if let Some(cycle) = dfs(w, colour, next, path) {
                            return Some(cycle);
                        }
                    }
                }
            }
            path.pop();
            colour.insert(v, 2);
            None
        }
        let next = |v: usize| -> Vec<usize> { inside(v).filter(|&w| !gate(w)).collect() };
        for &v in members.iter().filter(|&&v| !gate(v)) {
            if colour.contains_key(&v) {
                continue;
            }
            if let Some(cycle) = dfs(v, &mut colour, &next, &mut Vec::new()) {
                let names: Vec<String> = cycle.iter().map(|&v| short(name(v))).collect();
                return Err(format!(
                    "a cycle in the logic group passes no gate, so nothing bounds it: {}",
                    names.join(" -> ")
                ));
            }
        }
    }

    // Longest gate-free path from a non-gate `v` (its frame included) that stops anywhere or
    // ends with the next gate's frame.
    fn longest(
        v: usize,
        inside: &dyn Fn(usize) -> Vec<usize>,
        frame: &[u32],
        kind: &[Option<usize>],
        memo: &mut HashMap<usize, u32>,
    ) -> u32 {
        if let Some(&known) = memo.get(&v) {
            return known;
        }
        let mut deeper = 0;
        for w in inside(v) {
            deeper = deeper.max(if kind[w].is_some() {
                frame[w]
            } else {
                longest(w, inside, frame, kind, memo)
            });
        }
        let result = frame[v] + deeper;
        memo.insert(v, result);
        result
    }
    // Longest path from a non-node `v` (its frame included) to the entry of a node of kind `k`
    // (that node's frame not included) that passes no other node; None when no such path exists.
    // `kind` here is the node kind.
    fn to_gate(
        v: usize,
        k: usize,
        inside: &dyn Fn(usize) -> Vec<usize>,
        frame: &[u32],
        kind: &[Option<usize>],
        memo: &mut HashMap<(usize, usize), Option<u32>>,
    ) -> Option<u32> {
        if let Some(&known) = memo.get(&(v, k)) {
            return known;
        }
        let mut deeper: Option<u32> = None;
        for w in inside(v) {
            let here = match kind[w] {
                Some(found) if found == k => Some(0),
                Some(_) => None,
                None => to_gate(w, k, inside, frame, kind, memo),
            };
            deeper = match (deeper, here) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
        }
        let result = deeper.map(|d| frame[v] + d);
        memo.insert((v, k), result);
        result
    }
    let inside_vec = |v: usize| -> Vec<usize> { inside(v).collect() };
    let mut long_memo = HashMap::new();
    let mut gate_memo = HashMap::new();
    // From a node `w` reached inside the group: the longest stretch that ends at the next gate's
    // frame or anywhere before it; and the longest to a kind-`k` gate's entry.
    let mut stretch = |w: usize| {
        if gate(w) {
            frame[w]
        } else {
            longest(w, &inside_vec, frame, kind, &mut long_memo)
        }
    };
    let gates: Vec<usize> = members.iter().copied().filter(|&v| gate(v)).collect();

    let mut step = 0;
    for &g in &gates {
        let deeper = inside(g).map(&mut stretch).max().unwrap_or(0);
        step = step.max(frame[g] + deeper);
    }
    // Members something outside the group calls.
    let entered: Vec<usize> = members
        .iter()
        .copied()
        .filter(|&v| (0..adj.len()).any(|u| comp[u] != c && adj[u].contains(&v)))
        .collect();
    let prefix = entry + entered.iter().map(|&v| stretch(v)).max().unwrap_or(0);

    let mut reach = |w: usize, k: usize| match node[w] {
        Some(found) if found == k => Some(0),
        Some(_) => None,
        None => to_gate(w, k, &inside_vec, frame, node, &mut gate_memo),
    };
    let mut first = [None; 3];
    for (k, slot) in first.iter_mut().enumerate() {
        *slot = entered
            .iter()
            .filter_map(|&v| reach(v, k))
            .max()
            .map(|d| entry + d);
    }
    // Every (from, to) pair, `bb` and `ee` included: the summary shows a path the cook's walk
    // does not model.
    let mut edge = [[None; 3]; 3];
    for (from, row) in edge.iter_mut().enumerate() {
        for (to, slot) in row.iter_mut().enumerate() {
            let mut cost: Option<u32> = None;
            for &g in members.iter().filter(|&&g| node[g] == Some(from)) {
                let path = inside(g).filter_map(|w| reach(w, to)).max();
                if let Some(path) = path {
                    cost = Some(cost.unwrap_or(0).max(frame[g] + path));
                }
            }
            *slot = cost;
        }
    }
    let mut gate_frame = [0; 2];
    for &g in &gates {
        let k = kind[g].expect("a gate has a kind");
        gate_frame[k] = gate_frame[k].max(frame[g]);
    }

    let guard = limit as i64 - step as i64 - below as i64;
    // The first step must be able to open: entered at its deepest, the local its gate tests
    // (anywhere in its frame) must stay at or above the floor.
    let first_need = (0..2)
        .filter_map(|k| first[k].map(|d| (d + gate_frame[k], k)))
        .max();
    if let Some((need, k)) = first_need {
        if guard < need as i64 {
            return Err(format!(
                "the logic guard G={guard} (limit {limit} - step {step} - below {below}) sits above \
                 where a first {} step opens ({need} B: entry {entry} + path + its {} B frame); \
                 the stack reserve is too small for map logic",
                STEP_NAMES[k], gate_frame[k]
            ));
        }
    } else if guard < entry as i64 {
        return Err(format!(
            "the logic guard G={guard} (limit {limit} - step {step} - below {below}) sits above the \
             logic group's entry ({entry} B)"
        ));
    }
    let guard = guard as u32;
    if prefix + below > limit {
        return Err(format!(
            "the logic group's prefix ({prefix} B before any step opens) plus {below} B below it \
             passes the limit {limit} B"
        ));
    }
    Ok(Logic {
        guard,
        step,
        below,
        limit,
        entry,
        prefix,
        first,
        edge,
        gate_frame,
    })
}

/// The trailing identifier of a v0-mangled Rust symbol, for messages.
fn short(name: &str) -> String {
    let tail: String = name
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let digits = tail.trim_start_matches(|c: char| c.is_ascii_digit());
    digits.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    // main (16) calls f (24, recursive); f calls g (8).
    const DIS: &str = "\
80010000 <main>:
80010000: \taddiu\t$sp, $sp, -0x10 <x>
80010004: \tjal\t0x10010 <f>
80010008: \tnop
8001000c: \tjr\t$ra
80010010 <f>:
80010010: \taddiu\t$sp, $sp, -24 <x>
80010014: \tjal\t0x10010 <f>
80010018: \tnop
8001001c: \tjal\t0x10030 <g>
80010020: \tnop
80010024: \tjr\t$ra
80010030 <g>:
80010030: \taddiu\t$sp, $sp, -0x8 <x>
80010034: \tjr\t$ra
";

    #[test]
    fn a_recursion_nothing_bounds_is_an_error() {
        let error = analyse(DIS, "main", CAMPAIGN_DEPTHS, &[], 100_000).unwrap_err();
        assert!(error.contains("no known depth"), "{error}");
    }

    // main (16) -> trace (40, a clip-hull recursion).
    const TRACE: &str = "\
80010000 <main>:
80010000: \taddiu\t$sp, $sp, -0x10 <x>
80010004: \tjal\t0x10300 <_RNvNt5crate4phys7recurse>
80010008: \tjr\t$ra
80010300 <_RNvNt5crate4phys7recurse>:
80010300: \taddiu\t$sp, $sp, -40 <x>
80010304: \tjal\t0x10300 <_RNvNt5crate4phys7recurse>
80010308: \tjr\t$ra
";

    #[test]
    fn a_plain_bound_is_checked_against_the_limit() {
        let trace = 40 * CAMPAIGN_DEPTHS.clip_frames;
        let analysis = analyse(TRACE, "main", CAMPAIGN_DEPTHS, &[], 100_000).unwrap();
        assert_eq!(analysis.worst, 16 + trace);
        assert!(analysis.logic.is_none());
        let error = analyse(TRACE, "main", CAMPAIGN_DEPTHS, &[], 16 + trace - 1).unwrap_err();
        assert!(error.contains("passes the limit"), "{error}");
    }

    #[test]
    fn zeroed_frames_drop_out() {
        let full = analyse(TRACE, "main", CAMPAIGN_DEPTHS, &[], 100_000)
            .unwrap()
            .worst;
        let zeroed = analyse(TRACE, "main", CAMPAIGN_DEPTHS, &["main"], 100_000)
            .unwrap()
            .worst;
        assert_eq!(full - zeroed, 16);
    }

    #[test]
    fn a_missing_root_is_reported() {
        assert!(analyse(TRACE, "nope", CAMPAIGN_DEPTHS, &[], 100_000).is_err());
    }

    // main (16) -> use (100, gate) -> fire (20) -> use; use -> shatter (60, gate) -> fire;
    // use -> trace (40, clip-hull recursion).
    const LOGIC: &str = "\
80010000 <main>:
80010000: \taddiu\t$sp, $sp, -0x10 <x>
80010004: \tjal\t0x10100 <_RNv5crate16logic_use_entity>
80010008: \tjr\t$ra
80010100 <_RNv5crate16logic_use_entity>:
80010100: \taddiu\t$sp, $sp, -100 <x>
80010104: \tjal\t0x10200 <_RNv5crate4fire>
80010108: \tjal\t0x10300 <_RNvNt5crate4phys7recurse>
8001010c: \tjal\t0x10400 <_RNv5crate17shatter_breakable>
80010110: \tjr\t$ra
80010200 <_RNv5crate4fire>:
80010200: \taddiu\t$sp, $sp, -20 <x>
80010204: \tjal\t0x10100 <_RNv5crate16logic_use_entity>
80010208: \tjr\t$ra
80010300 <_RNvNt5crate4phys7recurse>:
80010300: \taddiu\t$sp, $sp, -40 <x>
80010304: \tjal\t0x10300 <_RNvNt5crate4phys7recurse>
80010308: \tjr\t$ra
80010400 <_RNv5crate17shatter_breakable>:
80010400: \taddiu\t$sp, $sp, -60 <x>
80010404: \tjal\t0x10200 <_RNv5crate4fire>
80010408: \tjr\t$ra
";

    #[test]
    fn the_guard_puts_the_logic_group_at_the_limit() {
        let limit = 10_000;
        let analysis = analyse(LOGIC, "main", CAMPAIGN_DEPTHS, &[], limit).unwrap();
        let logic = analysis.logic.clone().unwrap();
        let trace = 40 * CAMPAIGN_DEPTHS.clip_frames;
        // A use step: its frame, then fire, then the next use's frame.
        assert_eq!(logic.step, 100 + 20 + 100);
        assert_eq!(logic.below, trace);
        assert_eq!(logic.guard, limit - logic.step - trace);
        assert_eq!(logic.entry, 16);
        assert_eq!(logic.prefix, 16 + 100);
        assert_eq!(logic.first, [Some(16), None, None]);
        // uu: use + fire; ub: use calls shatter directly; bu: shatter + fire; bb: no path; this
        // link has no blast node.
        assert_eq!(
            logic.edge,
            [
                [Some(120), Some(100), None],
                [Some(80), None, None],
                [None, None, None]
            ]
        );
        assert_eq!(logic.gate_frame, [100, 60]);
        // The trace sits under the deepest open step, exactly at the limit.
        assert_eq!(analysis.worst, limit);
    }

    #[test]
    fn chains_are_priced_edge_by_edge() {
        let logic = analyse(LOGIC, "main", CAMPAIGN_DEPTHS, &[], 10_000)
            .unwrap()
            .logic
            .unwrap();
        let chain = ChainShape::parse("c1a0 uu=3 ub=1 ue=0 bu=0 be=0 eu=0 eb=0 first=use").unwrap();
        assert_eq!(logic.last_step_entry(&chain).unwrap(), 16 + 3 * 120 + 100);
        assert_eq!(
            logic.margin(&chain).unwrap(),
            logic.guard as i64 - (16 + 3 * 120 + 100 + 100)
        );
        let report = "c1a0 uu=3 ub=1 ue=0 bu=0 be=0 eu=0 eb=0 first=use\n\
                      c2a1 uu=1 ub=0 ue=0 bu=0 be=0 eu=0 eb=0 first=use\n";
        let (map, margin) = logic.check_chains(report).unwrap().unwrap();
        assert_eq!(map, "c1a0");
        assert_eq!(margin, logic.margin(&chain).unwrap());
        // Deep enough to reach the guard: the build fails, naming the map.
        let error = logic
            .check_chains("c3a2 uu=60 ub=0 ue=0 bu=0 be=0 eu=0 eb=0 first=use")
            .unwrap_err();
        assert!(error.contains("c3a2"), "{error}");
        // An edge the code has no path for cannot be priced.
        assert!(logic
            .check_chains("c3a2 uu=0 ub=1 ue=1 bu=0 be=0 eu=0 eb=0 first=use")
            .is_err());
        // A chain that starts on a gate nothing outside calls.
        assert!(logic
            .check_chains("c3a2 uu=0 ub=0 ue=0 bu=0 be=0 eu=0 eb=0 first=break")
            .is_err());
        // Every edge is named, and the old four-edge format is refused.
        assert!(ChainShape::parse("c3a2 uu=1 ub=0 ue=0 bu=0 be=0 eu=0 first=use").is_err());
        assert!(ChainShape::parse("c3a2 uu=1 ub=0 bu=0 bb=0 first=use").is_err());
    }

    // main (16) -> use (100, gate) and main -> grenade (12) -> blast (30).
    // use -> fire (20) -> use; use -> relay (8) -> fire; use -> explode (50) -> blast;
    // blast (30, the blast node) -> hit (40) -> shatter (60, gate) and hit -> fire;
    // shatter -> fire; shatter -> explode. The long uu path is use -> explode -> blast -> hit ->
    // fire -> use (290); a relay fire is use -> relay -> fire (128).
    const BLAST_LOGIC: &str = "\
80010000 <main>:
80010000: \taddiu\t$sp, $sp, -0x10 <x>
80010004: \tjal\t0x10100 <_RNv5crate16logic_use_entity>
80010008: \tjal\t0x10700 <_RNv5crate7grenade>
8001000c: \tjr\t$ra
80010100 <_RNv5crate16logic_use_entity>:
80010100: \taddiu\t$sp, $sp, -100 <x>
80010104: \tjal\t0x10200 <_RNv5crate4fire>
80010108: \tjal\t0x10500 <_RNv5crate5relay>
8001010c: \tjal\t0x10600 <_RNv5crate7explode>
80010110: \tjr\t$ra
80010200 <_RNv5crate4fire>:
80010200: \taddiu\t$sp, $sp, -20 <x>
80010204: \tjal\t0x10100 <_RNv5crate16logic_use_entity>
80010208: \tjr\t$ra
80010400 <_RNv5crate17shatter_breakable>:
80010400: \taddiu\t$sp, $sp, -60 <x>
80010404: \tjal\t0x10200 <_RNv5crate4fire>
80010408: \tjal\t0x10600 <_RNv5crate7explode>
8001040c: \tjr\t$ra
80010500 <_RNv5crate5relay>:
80010500: \taddiu\t$sp, $sp, -8 <x>
80010504: \tjal\t0x10200 <_RNv5crate4fire>
80010508: \tjr\t$ra
80010600 <_RNv5crate7explode>:
80010600: \taddiu\t$sp, $sp, -50 <x>
80010604: \tjal\t0x10800 <_RNv5crate13radius_damage>
80010608: \tjr\t$ra
80010700 <_RNv5crate7grenade>:
80010700: \taddiu\t$sp, $sp, -12 <x>
80010704: \tjal\t0x10800 <_RNv5crate13radius_damage>
80010708: \tjr\t$ra
80010800 <_RNv5crate13radius_damage>:
80010800: \taddiu\t$sp, $sp, -30 <x>
80010804: \tjal\t0x10900 <_RNv5crate3hit>
80010808: \tjr\t$ra
80010900 <_RNv5crate3hit>:
80010900: \taddiu\t$sp, $sp, -40 <x>
80010904: \tjal\t0x10400 <_RNv5crate17shatter_breakable>
80010908: \tjal\t0x10200 <_RNv5crate4fire>
8001090c: \tjr\t$ra
";

    #[test]
    fn a_blast_is_priced_as_its_own_node() {
        let logic = analyse(BLAST_LOGIC, "main", CAMPAIGN_DEPTHS, &[], 10_000)
            .unwrap()
            .logic
            .unwrap();
        // The relay fire, not the path through the blast; a use reaches a break only through it.
        let [use_, brk, blast] = logic.edge;
        assert_eq!(use_, [Some(100 + 8 + 20), None, Some(100 + 50)]);
        assert_eq!(brk, [Some(60 + 20), None, Some(60 + 50)]);
        assert_eq!(blast, [Some(30 + 40 + 20), Some(30 + 40), None]);
        // The step still spans the whole gate-free path to the next gate, through the blast.
        assert_eq!(logic.step, 100 + 50 + 30 + 40 + 20 + 100);
        // A grenade sets off a blast outside map logic: a chain may start there. The group's
        // entry is its deepest caller (main + grenade), and every first node is priced from it.
        assert_eq!(logic.entry, 16 + 12);
        assert_eq!(logic.first, [Some(28), None, Some(28)]);
        // Ten relays: priced at the fire, not at the blast.
        let relays = "c1a0 uu=9 ub=0 ue=0 bu=0 be=0 eu=0 eb=0 first=use";
        let chain = ChainShape::parse(relays).unwrap();
        assert_eq!(logic.last_step_entry(&chain).unwrap(), 28 + 9 * 128);
        // A crate domino set off by a grenade: blast, break, blast, break, then its fire.
        let chain =
            ChainShape::parse("c2a3 uu=0 ub=0 ue=0 bu=1 be=1 eu=0 eb=2 first=blast").unwrap();
        assert_eq!(
            logic.last_step_entry(&chain).unwrap(),
            28 + 2 * 70 + 110 + 80
        );
        assert!(logic.summary().contains("eu=90"), "{}", logic.summary());
        assert!(logic.summary().contains("bb=none"), "{}", logic.summary());
    }

    #[test]
    fn a_reserve_too_small_for_one_step_fails() {
        let trace = 40 * CAMPAIGN_DEPTHS.clip_frames;
        // Room for the step and the trace, but not for the first step's own frame above the guard.
        let error = analyse(LOGIC, "main", CAMPAIGN_DEPTHS, &[], 220 + trace + 50).unwrap_err();
        assert!(error.contains("guard"), "{error}");
    }

    #[test]
    fn a_cycle_without_a_gate_is_an_error() {
        // fire -> relay -> fire inside the logic group.
        let text = LOGIC.replace(
            "80010208: \tjr\t$ra\n",
            "80010208: \tjal\t0x10500 <_RNv5crate5relay>\n8001020c: \tjr\t$ra\n80010500 <_RNv5crate5relay>:\n80010500: \taddiu\t$sp, $sp, -8 <x>\n80010504: \tjal\t0x10200 <_RNv5crate4fire>\n80010508: \tjr\t$ra\n",
        );
        let error = analyse(&text, "main", CAMPAIGN_DEPTHS, &[], 10_000).unwrap_err();
        assert!(error.contains("passes no gate"), "{error}");
    }

    #[test]
    fn the_limit_keeps_a_quarter_and_the_48_bytes_above_main() {
        assert_eq!(limit_for(19_456), 15_516);
        // (bound + 48) * 1.25 <= reserve, and one byte more would not be.
        assert!((limit_for(19_456) + 48) * 5 <= 19_456 * 4);
        assert!((limit_for(19_456) + 1 + 48) * 5 > 19_456 * 4);
    }
}
