//! Lexical scan of the public Half-Life SDK server sources for the schedule
//! machine: task lists, schedules (tasks, interrupt conditions, sound mask),
//! which schedules a monster class can run, which tasks its StartTask and
//! RunTask special-case, and the condition bits it tests.
//!
//! This reads names and table shapes only; no SDK code is copied into any
//! output. Rows name C++ classes, functions and tables, never files or lines.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Id(String),
    Str(String),
    Num(String),
    P(char),
    Scope,
}

impl Tok {
    fn id(&self) -> Option<&str> {
        match self {
            Tok::Id(s) => Some(s),
            _ => None,
        }
    }
    fn is(&self, c: char) -> bool {
        matches!(self, Tok::P(x) if *x == c)
    }
}

/// Remove comments, keep string literals; preprocessor lines are returned apart.
fn strip(text: &str) -> (String, Vec<String>) {
    let b = text.as_bytes();
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                if b[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            i += 2;
            continue;
        }
        if c == b'"' || c == b'\'' {
            let q = c;
            out.push(c as char);
            i += 1;
            while i < b.len() && b[i] != q && b[i] != b'\n' {
                if b[i] == b'\\' {
                    out.push(b[i] as char);
                    i += 1;
                }
                if i < b.len() {
                    out.push(b[i] as char);
                }
                i += 1;
            }
            if i < b.len() && b[i] == q {
                out.push(q as char);
                i += 1;
            }
            continue;
        }
        out.push(c as char);
        i += 1;
    }
    let mut code = String::with_capacity(out.len());
    let mut pre = Vec::new();
    let mut cont = false;
    for line in out.lines() {
        let t = line.trim_start();
        if cont || t.starts_with('#') {
            cont = line.trim_end().ends_with('\\');
            pre.push(line.trim_end_matches('\\').to_string());
            code.push('\n');
            continue;
        }
        code.push_str(line);
        code.push('\n');
    }
    (code, pre)
}

pub fn tokenize(code: &str) -> Vec<Tok> {
    let b = code.as_bytes();
    let mut v = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            v.push(Tok::Id(code[s..i].to_string()));
        } else if c.is_ascii_digit()
            || (c == b'.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.') {
                i += 1;
            }
            v.push(Tok::Num(code[s..i].to_string()));
        } else if c == b'"' || c == b'\'' {
            let q = c;
            let s = i + 1;
            i += 1;
            while i < b.len() && b[i] != q {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            let e = i.min(b.len());
            if q == b'"' {
                v.push(Tok::Str(code[s..e].to_string()));
            } else {
                v.push(Tok::Num(code[s..e].to_string()));
            }
            i += 1;
        } else if c == b':' && b.get(i + 1) == Some(&b':') {
            v.push(Tok::Scope);
            i += 2;
        } else {
            v.push(Tok::P(c as char));
            i += 1;
        }
    }
    v
}

/// Index just past the brace group that opens at `open` (a `{`).
fn close_of(t: &[Tok], open: usize) -> usize {
    let mut d = 0i32;
    let mut i = open;
    while i < t.len() {
        if t[i].is('{') {
            d += 1;
        } else if t[i].is('}') {
            d -= 1;
            if d == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    t.len()
}

/// Split the inside of a brace group (open..close) at top-level commas.
fn split_top(t: &[Tok]) -> Vec<&[Tok]> {
    let mut out = Vec::new();
    let mut d = 0i32;
    let mut s = 0;
    for (i, x) in t.iter().enumerate() {
        match x {
            Tok::P('{') | Tok::P('(') | Tok::P('[') => d += 1,
            Tok::P('}') | Tok::P(')') | Tok::P(']') => d -= 1,
            Tok::P(',') if d == 0 => {
                out.push(&t[s..i]);
                s = i + 1;
            }
            _ => {}
        }
    }
    if s < t.len() {
        out.push(&t[s..]);
    }
    out.into_iter().filter(|p| !p.is_empty()).collect()
}

fn join(t: &[Tok]) -> String {
    let mut s = String::new();
    for x in t {
        match x {
            Tok::Id(v) | Tok::Num(v) => {
                if !s.is_empty() && !s.ends_with(['(', ' ']) {
                    s.push(' ');
                }
                s.push_str(v);
            }
            Tok::Str(v) => s.push_str(&format!("'{v}'")),
            Tok::P(c) => {
                if *c == ')' {
                    s = s.trim_end().to_string();
                }
                s.push(*c)
            }
            Tok::Scope => s.push_str("::"),
        }
    }
    s
}

#[derive(Clone, Debug, Default)]
pub struct Schedule {
    /// `slName#i`: element i of the Schedule_t array slName.
    pub id: String,
    pub array: String,
    pub elem: usize,
    pub label: String,
    pub task_list: String,
    pub interrupts: Vec<String>,
    pub sounds: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Func {
    pub class: String,
    pub name: String,
    pub body: Vec<Tok>,
}

#[derive(Default)]
pub struct Ai {
    /// Task_t array -> (task, argument text)
    pub task_lists: BTreeMap<String, Vec<(String, String)>>,
    pub schedules: Vec<Schedule>,
    /// class -> its DEFINE_CUSTOM_SCHEDULES list (array names); CBaseMonster's m_scheduleList.
    pub custom: BTreeMap<String, Vec<String>>,
    /// class -> base class (class declarations and IMPLEMENT_CUSTOM_SCHEDULES)
    pub base: BTreeMap<String, String>,
    pub funcs: BTreeMap<(String, String), Func>,
    /// bits_COND_ name -> bit index (single-bit conditions)
    pub cond_bits: BTreeMap<String, u32>,
    /// composite or aliased bits_COND_ name -> member single-bit names
    pub cond_alias: BTreeMap<String, Vec<String>>,
    /// TASK_ name -> enum it is declared in: `shared` or the owning C++ class when custom
    pub task_decl: BTreeMap<String, String>,
    /// SCHED_ name -> `shared` or the class whose custom enum declares it
    pub sched_decl: BTreeMap<String, String>,
    /// ACT_ id -> name
    pub activities: BTreeMap<i64, String>,
    /// entity classname -> C++ class
    pub link: BTreeMap<String, String>,
    /// `#define NAME <int>` for event-like names (AE, SCRIPT_EVENT, MONSTER_EVENT)
    pub event_defs: Vec<(String, i64, String)>,
}

fn parse_int(s: &str) -> Option<i64> {
    let s = s
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .trim();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

impl Ai {
    pub fn scan(dlls: &Path) -> Result<Ai, String> {
        let mut files: Vec<_> = fs::read_dir(dlls)
            .map_err(|e| format!("{}: {e}", dlls.display()))?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("cpp" | "h")))
            .collect();
        files.sort();
        let mut ai = Ai::default();
        let mut enum_files: Vec<(String, Vec<Tok>)> = Vec::new();
        for f in &files {
            let bytes = fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?;
            let text = String::from_utf8_lossy(&bytes);
            let (code, pre) = strip(&text);
            ai.scan_defines(&pre);
            let t = tokenize(&code);
            ai.scan_tokens(&t);
            enum_files.push((f.file_name().unwrap().to_string_lossy().to_string(), t));
        }
        // Custom task and schedule enums: owner = the class whose StartTask/RunTask
        // (tasks) or GetScheduleOfType (schedules) names it, else the class of the
        // file's custom schedule list.
        for (_, t) in &enum_files {
            ai.scan_enums(t);
        }
        ai.resolve_owners();
        Ok(ai)
    }

    fn scan_defines(&mut self, pre: &[String]) {
        for l in pre {
            let t = l.trim_start().trim_start_matches('#').trim_start();
            let Some(rest) = t.strip_prefix("define") else {
                continue;
            };
            let rest = rest.trim();
            let mut it = rest.splitn(2, char::is_whitespace);
            let name = it.next().unwrap_or("").to_string();
            let val = it.next().unwrap_or("").trim().to_string();
            if name.starts_with("bits_COND_") {
                if let Some(p) = val.find("<<") {
                    let n: String = val[p + 2..]
                        .chars()
                        .filter(|c| c.is_ascii_digit())
                        .collect();
                    if let Ok(n) = n.parse() {
                        self.cond_bits.insert(name, n);
                        continue;
                    }
                }
                let members: Vec<String> = val
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .filter(|w| w.starts_with("bits_COND_"))
                    .map(str::to_string)
                    .collect();
                if !members.is_empty() {
                    self.cond_alias.insert(name, members);
                }
            } else if name.contains("_AE_")
                || name.starts_with("SCRIPT_EVENT_")
                || name.starts_with("MONSTER_EVENT_")
                || name.starts_with("EVENT_")
            {
                if let Some(v) = parse_int(val.split_whitespace().next().unwrap_or("")) {
                    self.event_defs.push((name, v, String::new()));
                }
            }
        }
    }

    fn scan_tokens(&mut self, t: &[Tok]) {
        let mut i = 0;
        let mut depth = 0i32;
        while i < t.len() {
            let x = &t[i];
            if x.is('{') {
                depth += 1;
                i += 1;
                continue;
            }
            if x.is('}') {
                depth -= 1;
                i += 1;
                continue;
            }
            if depth != 0 {
                i += 1;
                continue;
            }
            // LINK_ENTITY_TO_CLASS( ent, Class )
            if x.id() == Some("LINK_ENTITY_TO_CLASS") {
                if let (Some(a), Some(b)) = (
                    t.get(i + 2).and_then(Tok::id),
                    t.get(i + 4).and_then(Tok::id),
                ) {
                    self.link
                        .entry(a.to_ascii_lowercase())
                        .or_insert_with(|| b.to_string());
                }
                i += 1;
                continue;
            }
            // class Name : public Base {
            if matches!(x.id(), Some("class") | Some("struct")) {
                if let Some(name) = t.get(i + 1).and_then(Tok::id) {
                    if t.get(i + 2).is_some_and(|y| y.is(':')) {
                        let mut j = i + 3;
                        while j < t.len() && !t[j].is('{') && !t[j].is(';') {
                            if let Some(b) = t[j].id() {
                                if !matches!(b, "public" | "private" | "protected" | "virtual") {
                                    self.base
                                        .entry(name.to_string())
                                        .or_insert_with(|| b.to_string());
                                    break;
                                }
                            }
                            j += 1;
                        }
                    }
                }
                i += 1;
                continue;
            }
            if x.id() == Some("IMPLEMENT_CUSTOM_SCHEDULES") {
                if let (Some(a), Some(b)) = (
                    t.get(i + 2).and_then(Tok::id),
                    t.get(i + 4).and_then(Tok::id),
                ) {
                    self.base.insert(a.to_string(), b.to_string());
                }
                i += 1;
                continue;
            }
            if x.id() == Some("DEFINE_CUSTOM_SCHEDULES") {
                if let Some(c) = t.get(i + 2).and_then(Tok::id) {
                    let c = c.to_string();
                    if let Some(open) = (i..t.len().min(i + 8)).find(|&j| t[j].is('{')) {
                        let close = close_of(t, open);
                        let list = t[open + 1..close - 1]
                            .iter()
                            .filter_map(Tok::id)
                            .map(str::to_string)
                            .collect();
                        self.custom.insert(c, list);
                        i = close;
                        continue;
                    }
                }
            }
            // Task_t tlName[] = { ... };
            if x.id() == Some("Task_t") && t.get(i + 2).is_some_and(|y| y.is('[')) {
                if let Some(name) = t.get(i + 1).and_then(Tok::id) {
                    if let Some(open) = (i..t.len().min(i + 8)).find(|&j| t[j].is('{')) {
                        let close = close_of(t, open);
                        let mut list = Vec::new();
                        for el in split_top(&t[open + 1..close - 1]) {
                            if el.first().is_some_and(|y| y.is('{')) && el.len() >= 2 {
                                let inner = &el[1..el.len() - 1];
                                let parts = split_top(inner);
                                if let Some(task) =
                                    parts.first().and_then(|p| p.first()).and_then(Tok::id)
                                {
                                    let arg = parts.get(1).map(|p| {
                                        // drop a leading `( float )` cast
                                        let p: &[Tok] =
                                            if p.len() > 3 && p[0].is('(') && p[2].is(')') {
                                                &p[3..]
                                            } else {
                                                p
                                            };
                                        join(p)
                                    });
                                    list.push((task.to_string(), arg.unwrap_or_default()));
                                }
                            }
                        }
                        self.task_lists.insert(name.to_string(), list);
                        i = close;
                        continue;
                    }
                }
            }
            // Schedule_t slName[] = { {...}, ... };  and  Schedule_t *C::m_scheduleList[] = {...}
            if x.id() == Some("Schedule_t") {
                if t.get(i + 1).is_some_and(|y| y.is('*'))
                    && t.get(i + 3) == Some(&Tok::Scope)
                    && t.get(i + 4).and_then(Tok::id) == Some("m_scheduleList")
                {
                    let c = t[i + 2].id().unwrap_or("").to_string();
                    if let Some(open) = (i..t.len().min(i + 10)).find(|&j| t[j].is('{')) {
                        let close = close_of(t, open);
                        let list = t[open + 1..close - 1]
                            .iter()
                            .filter_map(Tok::id)
                            .map(str::to_string)
                            .collect();
                        self.custom.insert(c, list);
                        i = close;
                        continue;
                    }
                }
                if let (Some(name), true) = (
                    t.get(i + 1).and_then(Tok::id),
                    t.get(i + 2).is_some_and(|y| y.is('[')),
                ) {
                    if let Some(open) = (i..t.len().min(i + 8)).find(|&j| t[j].is('{')) {
                        let close = close_of(t, open);
                        for (k, el) in split_top(&t[open + 1..close - 1]).into_iter().enumerate() {
                            if !(el.first().is_some_and(|y| y.is('{')) && el.len() >= 2) {
                                continue;
                            }
                            let parts = split_top(&el[1..el.len() - 1]);
                            let ids = |p: Option<&&[Tok]>, pre: &str| -> Vec<String> {
                                p.map(|p| {
                                    p.iter()
                                        .filter_map(Tok::id)
                                        .filter(|s| s.starts_with(pre))
                                        .map(str::to_string)
                                        .collect()
                                })
                                .unwrap_or_default()
                            };
                            let label = parts
                                .get(4)
                                .and_then(|p| {
                                    p.iter().find_map(|y| {
                                        if let Tok::Str(s) = y {
                                            Some(s.clone())
                                        } else {
                                            None
                                        }
                                    })
                                })
                                .unwrap_or_default();
                            self.schedules.push(Schedule {
                                id: format!("{name}#{k}"),
                                array: name.to_string(),
                                elem: k,
                                label,
                                task_list: parts
                                    .first()
                                    .and_then(|p| p.first())
                                    .and_then(Tok::id)
                                    .unwrap_or("")
                                    .to_string(),
                                interrupts: ids(parts.get(2), "bits_COND_"),
                                sounds: ids(parts.get(3), "bits_SOUND_"),
                            });
                        }
                        i = close;
                        continue;
                    }
                }
            }
            // Function definition: [ret] Class :: Name ( ... ) [const] {
            if let (Some(c), Some(Tok::Scope), Some(n)) =
                (x.id(), t.get(i + 1), t.get(i + 2).and_then(Tok::id))
            {
                if t.get(i + 3).is_some_and(|y| y.is('(')) {
                    let mut d = 0;
                    let mut j = i + 3;
                    while j < t.len() {
                        if t[j].is('(') {
                            d += 1;
                        } else if t[j].is(')') {
                            d -= 1;
                            if d == 0 {
                                break;
                            }
                        }
                        j += 1;
                    }
                    let mut k = j + 1;
                    while k < t.len() && t[k].id() == Some("const") {
                        k += 1;
                    }
                    // constructor initialiser lists are rare in dlls/; skip them
                    if t.get(k).is_some_and(|y| y.is('{')) {
                        let close = close_of(t, k);
                        self.funcs.insert(
                            (c.to_string(), n.to_string()),
                            Func {
                                class: c.to_string(),
                                name: n.to_string(),
                                body: t[k + 1..close - 1].to_vec(),
                            },
                        );
                        i = close;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }

    /// enum { TASK_X = LAST_COMMON_TASK + 1, ... } and the shared enums.
    fn scan_enums(&mut self, t: &[Tok]) {
        let mut i = 0;
        while i < t.len() {
            if t[i].id() == Some("enum") {
                if let Some(open) = (i..t.len().min(i + 4)).find(|&j| t[j].is('{')) {
                    let close = close_of(t, open);
                    let body = &t[open + 1..close - 1];
                    let names: Vec<&str> = split_top(body)
                        .iter()
                        .filter_map(|p| p.first().and_then(Tok::id))
                        .collect();
                    let custom = body.iter().any(|y| {
                        matches!(
                            y.id(),
                            Some("LAST_COMMON_TASK") | Some("LAST_COMMON_SCHEDULE")
                        )
                    });
                    for n in &names {
                        let owner = if custom {
                            "?".to_string()
                        } else {
                            "shared".to_string()
                        };
                        if n.starts_with("TASK_") {
                            self.task_decl.entry(n.to_string()).or_insert(owner);
                        } else if n.starts_with("SCHED_") {
                            self.sched_decl.entry(n.to_string()).or_insert(owner);
                        } else if n.starts_with("ACT_") {
                            // activity enum: implicit values, `= n` honoured
                        }
                    }
                    // Activities: sequential with explicit `= n`.
                    if names.iter().any(|n| *n == "ACT_IDLE") {
                        let mut v = -1i64;
                        for p in split_top(body) {
                            let Some(n) = p.first().and_then(Tok::id) else {
                                continue;
                            };
                            if p.len() >= 3 && p[1].is('=') {
                                if let Tok::Num(s) = &p[2] {
                                    v = parse_int(s).unwrap_or(v + 1);
                                } else {
                                    v += 1;
                                }
                            } else {
                                v += 1;
                            }
                            self.activities.insert(v, n.to_string());
                        }
                    }
                    i = close;
                    continue;
                }
            }
            i += 1;
        }
    }

    fn resolve_owners(&mut self) {
        let mut task_owner: BTreeMap<String, String> = BTreeMap::new();
        for ((c, f), func) in &self.funcs {
            if f == "StartTask" || f == "RunTask" {
                for w in func.body.windows(2) {
                    if w[0].id() == Some("case") {
                        if let Some(n) = w[1].id() {
                            if self.task_decl.get(n).map(String::as_str) == Some("?") {
                                task_owner.entry(n.to_string()).or_insert(c.clone());
                            }
                        }
                    }
                }
            }
        }
        for (k, v) in self.task_decl.iter_mut() {
            if v == "?" {
                *v = task_owner
                    .get(k)
                    .cloned()
                    .unwrap_or_else(|| "custom (no handler found)".into());
            }
        }
        let mut sched_owner: BTreeMap<String, String> = BTreeMap::new();
        for ((c, f), func) in &self.funcs {
            if f == "GetScheduleOfType" {
                for w in func.body.windows(2) {
                    if w[0].id() == Some("case") {
                        if let Some(n) = w[1].id() {
                            sched_owner.entry(n.to_string()).or_insert(c.clone());
                        }
                    }
                }
            }
        }
        for (k, v) in self.sched_decl.iter_mut() {
            if v == "?" {
                *v = sched_owner
                    .get(k)
                    .cloned()
                    .unwrap_or_else(|| "custom (no case found)".into());
            }
        }
    }

    pub fn chain(&self, class: &str) -> Vec<String> {
        let mut v = vec![class.to_string()];
        let mut c = class.to_string();
        while let Some(b) = self.base.get(&c) {
            if v.contains(b) {
                break;
            }
            v.push(b.clone());
            c = b.clone();
        }
        v
    }

    pub fn is_monster(&self, class: &str) -> bool {
        self.chain(class).iter().any(|c| c == "CBaseMonster")
    }

    /// The implementation of `func` a `class` object runs (virtual dispatch), plus
    /// every base implementation it reaches through an explicit `Base::func` call.
    pub fn impls(&self, class: &str, func: &str) -> Vec<&Func> {
        let chain = self.chain(class);
        let mut out = Vec::new();
        let mut start = 0;
        loop {
            let Some((pos, f)) = chain[start..].iter().enumerate().find_map(|(p, c)| {
                self.funcs
                    .get(&(c.clone(), func.to_string()))
                    .map(|f| (start + p, f))
            }) else {
                break;
            };
            out.push(f);
            // explicit base call: any `X :: func` in the body with X further down the chain
            let calls_base = f.body.windows(3).any(|w| {
                w[1] == Tok::Scope
                    && w[2].id() == Some(func)
                    && w[0]
                        .id()
                        .is_some_and(|b| chain[pos + 1..].iter().any(|c| c == b))
            });
            if !calls_base {
                break;
            }
            start = pos + 1;
        }
        out
    }

    /// Every function name defined anywhere in the class chain.
    fn chain_funcs(&self, class: &str) -> BTreeSet<String> {
        let chain = self.chain(class);
        self.funcs
            .keys()
            .filter(|(c, _)| chain.contains(c))
            .map(|(_, f)| f.clone())
            .collect()
    }

    /// Schedules a SCHED_ type yields for this class: (schedule ids `slX#k`, redirects to other SCHED_ types).
    /// Code ahead of the switch (the houndeye's asleep test) applies to every type.
    fn sched_of_type(&self, class: &str, ty: &str) -> (BTreeSet<String>, BTreeSet<String>) {
        let mut ids = BTreeSet::new();
        let mut redirects = BTreeSet::new();
        let chain = self.chain(class);
        let known = self.known_arrays();
        for (pos, c) in chain.iter().enumerate() {
            let Some(f) = self.funcs.get(&(c.clone(), "GetScheduleOfType".into())) else {
                continue;
            };
            let groups = case_groups(&f.body);
            let hit = groups
                .iter()
                .find(|(labels, _)| labels.iter().any(|l| l == ty));
            let mut bodies: Vec<&Vec<Tok>> = groups
                .iter()
                .filter(|(l, _)| l.is_empty())
                .map(|(_, b)| b)
                .collect();
            match hit {
                Some((_, b)) => bodies.push(b),
                None => {
                    if let Some((_, b)) = groups
                        .iter()
                        .find(|(labels, _)| labels.iter().any(|l| l == "default"))
                    {
                        bodies.push(b);
                    }
                }
            }
            let mut falls_to_base = hit.is_none()
                && bodies.len() <= 1
                && groups
                    .iter()
                    .all(|(l, _)| !l.iter().any(|x| x == "default"));
            for body in bodies {
                ids.extend(sched_refs(body, &known));
                for (k, w) in body.iter().enumerate() {
                    if let Some(id) = w.id() {
                        if id.starts_with("SCHED_") && id != ty {
                            redirects.insert(id.to_string());
                        }
                        if id == "GetScheduleOfType" && k >= 2 && body[k - 1] == Tok::Scope {
                            if body[k - 2]
                                .id()
                                .is_some_and(|b| chain[pos + 1..].iter().any(|x| x == b))
                            {
                                falls_to_base = true;
                            }
                        }
                    }
                }
            }
            if !falls_to_base {
                return (ids, redirects);
            }
        }
        (ids, redirects)
    }

    fn known_arrays(&self) -> BTreeMap<String, usize> {
        let mut m = BTreeMap::new();
        for s in &self.schedules {
            *m.entry(s.array.clone()).or_insert(0) += 1;
        }
        m
    }

    /// Reachable schedules of a monster class: the SCHED_ types its functions ask for
    /// (virtual dispatch through the chain), closed over GetScheduleOfType redirects and
    /// TASK_SET_SCHEDULE / TASK_SET_FAIL_SCHEDULE arguments; plus schedule arrays its
    /// functions name directly (ChangeSchedule(slX), return slX).
    pub fn reachable(&self, class: &str) -> ClassAi {
        let known = self.known_arrays();
        let mut types: BTreeSet<String> = BTreeSet::new();
        let mut direct: BTreeSet<String> = BTreeSet::new();
        let mut conds: BTreeSet<String> = BTreeSet::new();
        let mut funcs_used: Vec<(String, String)> = Vec::new();
        for f in self.chain_funcs(class) {
            for imp in self.impls(class, &f) {
                funcs_used.push((imp.class.clone(), imp.name.clone()));
                let in_sot = imp.name == "GetScheduleOfType";
                let b = &imp.body;
                if !in_sot {
                    direct.extend(sched_refs(b, &known));
                }
                for (k, w) in b.iter().enumerate() {
                    let Some(id) = w.id() else { continue };
                    if id.starts_with("SCHED_") {
                        let is_case = k > 0 && b[k - 1].id() == Some("case");
                        if !(in_sot && is_case) && !in_sot {
                            types.insert(id.to_string());
                        }
                    }
                    if id.starts_with("bits_COND_") {
                        conds.insert(id.to_string());
                    }
                }
            }
        }
        let mut arrays: BTreeMap<String, BTreeSet<String>> = BTreeMap::new(); // array -> via types
        for a in &direct {
            arrays
                .entry(a.clone())
                .or_default()
                .insert("(named directly)".into());
        }
        let mut seen_types = BTreeSet::new();
        let mut queue: Vec<String> = types.iter().cloned().collect();
        let mut arrays_done: BTreeSet<String> = BTreeSet::new();
        loop {
            while let Some(ty) = queue.pop() {
                if !seen_types.insert(ty.clone()) {
                    continue;
                }
                let (arrs, redir) = self.sched_of_type(class, &ty);
                for a in arrs {
                    arrays.entry(a).or_default().insert(ty.clone());
                }
                queue.extend(redir);
            }
            // task arguments that name schedule types
            let mut more = false;
            let pending: Vec<String> = arrays
                .keys()
                .filter(|a| !arrays_done.contains(*a))
                .cloned()
                .collect();
            for a in pending {
                arrays_done.insert(a.clone());
                for s in self.schedules.iter().filter(|s| s.id == a) {
                    for (task, arg) in self
                        .task_lists
                        .get(&s.task_list)
                        .map(Vec::as_slice)
                        .unwrap_or(&[])
                    {
                        if task == "TASK_SET_SCHEDULE" || task == "TASK_SET_FAIL_SCHEDULE" {
                            for w in arg.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                                if w.starts_with("SCHED_") && !seen_types.contains(w) {
                                    queue.push(w.to_string());
                                    more = true;
                                }
                            }
                        }
                    }
                }
            }
            if !more && queue.is_empty() {
                break;
            }
        }
        let mut handled: Vec<(String, String, String)> = Vec::new();
        for fname in ["StartTask", "RunTask"] {
            for imp in self.impls(class, fname) {
                for w in imp.body.windows(2) {
                    if w[0].id() == Some("case") {
                        if let Some(n) = w[1].id() {
                            if n.starts_with("TASK_") {
                                handled.push((imp.class.clone(), fname.to_string(), n.to_string()));
                            }
                        }
                    }
                }
            }
        }
        ClassAi {
            arrays,
            conds_tested: conds,
            handled,
            funcs_used,
        }
    }

    /// Expand a condition name to single bits.
    pub fn expand_cond(&self, name: &str) -> Vec<String> {
        if self.cond_bits.contains_key(name) {
            return vec![name.to_string()];
        }
        let mut out = Vec::new();
        let mut stack = vec![name.to_string()];
        let mut seen = BTreeSet::new();
        while let Some(n) = stack.pop() {
            if !seen.insert(n.clone()) {
                continue;
            }
            if self.cond_bits.contains_key(&n) {
                out.push(n);
            } else if let Some(m) = self.cond_alias.get(&n) {
                stack.extend(m.iter().cloned());
            } else {
                out.push(n);
            }
        }
        out.sort();
        out.dedup();
        out
    }
}

pub struct ClassAi {
    /// schedule id `slX#k` -> the SCHED_ types (or "(named directly)") that reach it
    pub arrays: BTreeMap<String, BTreeSet<String>>,
    pub conds_tested: BTreeSet<String>,
    /// (implementing class, StartTask|RunTask, task)
    pub handled: Vec<(String, String, String)>,
    #[allow(dead_code)]
    pub funcs_used: Vec<(String, String)>,
}

/// Schedule ids a token run names: `slX[k]` is element k, a bare `slX` element 0.
fn sched_refs(t: &[Tok], known: &BTreeMap<String, usize>) -> Vec<String> {
    let mut out = Vec::new();
    for (i, w) in t.iter().enumerate() {
        let Some(id) = w.id() else { continue };
        let Some(&n) = known.get(id) else { continue };
        let elem = match (t.get(i + 1), t.get(i + 2), t.get(i + 3)) {
            (Some(a), Some(Tok::Num(k)), Some(b)) if a.is('[') && b.is(']') => {
                k.parse::<usize>().ok()
            }
            (Some(a), _, _) if a.is('[') => None, // computed index: every element
            _ => Some(0),
        };
        match elem {
            Some(k) => out.push(format!("{id}#{k}")),
            None => out.extend((0..n).map(|k| format!("{id}#{k}"))),
        }
    }
    out
}

/// Groups of a switch body by its `case SCHED_X:` labels (labels, tokens until the next SCHED_ label).
fn case_groups(body: &[Tok]) -> Vec<(Vec<String>, Vec<Tok>)> {
    let mut out: Vec<(Vec<String>, Vec<Tok>)> = Vec::new();
    let mut i = 0;
    let mut cur: Option<(Vec<String>, Vec<Tok>)> = Some((Vec::new(), Vec::new()));
    let mut last_was_label = false;
    while i < body.len() {
        let is_label = body[i].id() == Some("case")
            && body
                .get(i + 1)
                .and_then(Tok::id)
                .is_some_and(|n| n.starts_with("SCHED_"))
            && body.get(i + 2).is_some_and(|y| y.is(':'));
        let is_default =
            body[i].id() == Some("default") && body.get(i + 1).is_some_and(|y| y.is(':'));
        if is_label || is_default {
            let name = if is_default {
                "default".to_string()
            } else {
                body[i + 1].id().unwrap().to_string()
            };
            if last_was_label {
                if let Some(c) = cur.as_mut() {
                    c.0.push(name);
                }
            } else {
                if let Some(c) = cur.take() {
                    out.push(c);
                }
                cur = Some((vec![name], Vec::new()));
            }
            last_was_label = true;
            i += if is_default { 2 } else { 3 };
            continue;
        }
        last_was_label = false;
        if let Some(c) = cur.as_mut() {
            c.1.push(body[i].clone());
        }
        i += 1;
    }
    if let Some(c) = cur {
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"
#define bits_COND_A ( 1 << 3 )
#define bits_COND_B ( 1 << 4 )
#define bits_COND_AB (bits_COND_A | bits_COND_B)
enum { TASK_X = LAST_COMMON_TASK + 1, TASK_Y };
class CFoo : public CBaseMonster { public: void StartTask(Task_t*); };
Task_t tlFoo[] = { { TASK_STOP_MOVING, (float)0 }, { TASK_SET_SCHEDULE, (float)SCHED_FOO_B } };
Task_t tlBar[] = { { TASK_X, (float)2 } };
Schedule_t slFoo[] = { { tlFoo, ARRAYSIZE(tlFoo), bits_COND_A | bits_COND_B, 0, "Foo" } };
Schedule_t slBar[] = { { tlBar, ARRAYSIZE(tlBar), bits_COND_AB, bits_SOUND_COMBAT, "Bar" }, { tlBar, 1, 0, 0, "Bar2" } };
DEFINE_CUSTOM_SCHEDULES( CFoo ) { slFoo, slBar };
IMPLEMENT_CUSTOM_SCHEDULES( CFoo, CBaseMonster );
Schedule_t *CFoo :: GetScheduleOfType ( int Type ) {
  switch (Type) { case SCHED_FOO_A: return slFoo; case SCHED_FOO_B: case SCHED_FOO_C: return &slBar[1];
  default: return CBaseMonster :: GetScheduleOfType(Type); }
}
Schedule_t *CFoo :: GetSchedule( void ) { if (HasConditions(bits_COND_A)) return GetScheduleOfType(SCHED_FOO_A); return CBaseMonster::GetSchedule(); }
void CFoo :: StartTask ( Task_t *pTask ) { switch (pTask->iTask) { case TASK_X: break; default: CBaseMonster::StartTask(pTask); } }
"#;

    fn ai() -> Ai {
        let (code, pre) = strip(SRC);
        let mut ai = Ai::default();
        ai.scan_defines(&pre);
        let t = tokenize(&code);
        ai.scan_tokens(&t);
        ai.scan_enums(&t);
        ai.resolve_owners();
        ai
    }

    #[test]
    fn tables_and_reachability() {
        let a = ai();
        assert_eq!(
            a.task_lists["tlFoo"][1],
            ("TASK_SET_SCHEDULE".to_string(), "SCHED_FOO_B".to_string())
        );
        assert_eq!(a.schedules.len(), 3);
        assert_eq!(a.schedules[1].sounds, vec!["bits_SOUND_COMBAT"]);
        assert_eq!(
            a.expand_cond("bits_COND_AB"),
            vec!["bits_COND_A", "bits_COND_B"]
        );
        assert_eq!(a.task_decl["TASK_X"], "CFoo");
        assert_eq!(a.base["CFoo"], "CBaseMonster");
        let r = a.reachable("CFoo");
        assert!(r.arrays.contains_key("slFoo#0"));
        // SCHED_FOO_B reached through tlFoo's TASK_SET_SCHEDULE
        assert!(r.arrays.contains_key("slBar#1"));
        assert!(!r.arrays.contains_key("slBar#0"));
        assert!(r.handled.iter().any(|(_, _, t)| t == "TASK_X"));
    }
}
