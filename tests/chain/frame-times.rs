//! One-pass timing report for a successful cold controller journey.
//! Read the existing gate artifacts without starting the emulator again.
//! See README.md for the tick-log watches and reproducible invocation.

use std::{
    collections::BTreeMap,
    fmt::Write,
    fs::File,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::ExitCode,
};

const HZ: u64 = 33_868_800;
const HEADER: &str = "scope\tticks\tbus\tcpu\tflips\tfps\tmoving_flips\tmoving_bus\tmoving_fps\tmoving_p95ms\tmoving_worst_ms\tworst_tick\tle68_pct\tge200_frames\tge200_time_pct\tge500_frames";

#[derive(Default)]
struct Stats {
    ticks: u64,
    bus: u64,
    cpu: u64,
    flips: u64,
    frames: Vec<(u64, u64)>,
}

impl Stats {
    fn add(&mut self, delta: u64, cpu: u64, flip: bool, frame: Option<(u64, u64)>) {
        self.ticks += 1;
        self.bus += delta;
        self.cpu += cpu;
        self.flips += u64::from(flip);
        if let Some(value) = frame {
            self.frames.push(value);
        }
    }
    fn emit(&mut self, name: &str, s: &mut String) {
        self.frames.sort_unstable();
        let n = self.frames.len();
        let cycles = self.frames.iter().map(|v| v.0).sum::<u64>();
        let p95 = self
            .frames
            .get((n * 95).div_ceil(100).saturating_sub(1))
            .copied()
            .unwrap_or_default()
            .0;
        let worst = self.frames.last().copied().unwrap_or_default();
        let mut fast = 0;
        let mut long = 0;
        let mut long_bus = 0;
        let mut half_second = 0;
        for &(time, _) in &self.frames {
            if time * 1000 <= 68 * HZ {
                fast += 1;
            }
            if time >= HZ / 5 {
                long += 1;
                long_bus += time;
            }
            if time >= HZ / 2 {
                half_second += 1;
            }
        }
        let rate = |top: u64, bottom: u64| {
            if bottom == 0 {
                0.
            } else {
                top as f64 / bottom as f64
            }
        };
        writeln!(
            s,
            "{name}\t{}\t{}\t{}\t{}\t{:.3}\t{n}\t{cycles}\t{:.3}\t{:.1}\t{:.1}\t{}\t{:.2}\t{long}\t{:.2}\t{half_second}",
            self.ticks,
            self.bus,
            self.cpu,
            self.flips,
            rate(self.flips * HZ, self.bus),
            rate(n as u64 * HZ, cycles),
            rate(p95 * 1000, HZ),
            rate(worst.0 * 1000, HZ),
            worst.1,
            rate(100 * fast, n as u64),
            rate(100 * long_bus, cycles)
        )
        .unwrap();
    }
}

fn report(log: &str, ticks: impl BufRead) -> Result<String, String> {
    let mut loads = BTreeMap::new();
    let mut expected = None;
    for line in log.lines() {
        let p: Vec<_> = line.split_whitespace().collect();
        match p.as_slice() {
            ["[gate]", "tick", _, "step", step, map, "loads"] => {
                let k = step.parse::<u64>().map_err(|_| "invalid map step")?;
                if loads.insert(k, *map).is_some() {
                    return Err("duplicate map step".into());
                }
            }
            ["PASS", ..] if line.starts_with("PASS ") => {
                if expected.is_some() || !line.contains(" 0 fail |") {
                    return Err("expected one passing journey".into());
                }
                expected = p
                    .windows(2)
                    .find(|v| v[1] == "ticks")
                    .and_then(|v| v[0].parse::<u64>().ok());
            }
            ["FAIL", ..] => return Err("journey contains a failed check".into()),
            _ => {}
        }
    }
    let expected = expected.ok_or("missing passing journey and tick count")?;
    if loads.is_empty() {
        return Err("no map loads in gate log".into());
    }
    let mut lines = ticks.lines();
    let header = lines
        .next()
        .ok_or("empty tick log")?
        .map_err(|e| e.to_string())?;
    let mut columns = Vec::new();
    for field in [
        "boot",
        "tick",
        "step",
        "bus_cycles",
        "cycle_delta",
        "cpu_delta",
        "flipped",
        "SIM",
        "X",
        "Y",
        "Z",
        "YAW",
    ] {
        let mut it = header.split(',').enumerate().filter(|(_, s)| *s == field);
        columns.push(
            it.next()
                .ok_or_else(|| format!("missing column {field}"))?
                .0,
        );
        if it.next().is_some() {
            return Err(format!("duplicate column {field}"));
        }
    }
    let mut cold = Stats::default();
    let mut all = Stats::default();
    let mut maps: BTreeMap<&str, Stats> = BTreeMap::new();
    let mut prior = None;
    let mut leg = None;
    // Visit columns once in file order. A long trace can have over a hundred
    // extra RAM watches and we only parse the fields above.
    let mut order: Vec<_> = columns.into_iter().enumerate().collect();
    order.sort_unstable_by_key(|&(_, col)| col);
    let mut last_step = 0;
    for (idx, row) in lines.enumerate() {
        let row = row.map_err(|e| e.to_string())?;
        let mut cells = row.split(',');
        let mut next = 0;
        let mut values = [0u64; 12];
        for &(i, col) in &order {
            values[i] = cells
                .nth(col - next)
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| format!("invalid cell in row {}, column {}", idx + 2, col + 1))?;
            next = col + 1;
        }
        let [boot, tick, step, bus, delta, cpu, flip, sim, x, y, z, yaw] = values;
        if boot != 1
            || tick != cold.ticks + 1
            || cold.bus.checked_add(delta) != Some(bus)
            || bus > u64::MAX / 1000
            || cpu > delta
            || step < last_step
            || delta == 0
            || flip > 1
        {
            return Err(format!(
                "discontinuous or invalid timing at row {}",
                idx + 2
            ));
        }
        last_step = step;
        cold.add(delta, cpu, flip == 1, None);
        let Some((&visit, &name)) = loads.range(..=step).next_back() else {
            continue;
        };
        // Do not bridge map loads, even when returning to the same room.
        if leg != Some(visit) {
            prior = None;
            leg = Some(visit);
        }
        let mut frame = None;
        if flip == 1 {
            // Both watches read a word at a 16-bit symbol.
            let pos = [x, y, z, yaw & 65535];
            let sim = sim & 65535;
            if let Some((then, old, old_sim)) = prior {
                if pos != old && sim > old_sim {
                    frame = Some((bus - then, tick));
                }
            }
            prior = Some((bus, pos, sim));
        }
        all.add(delta, cpu, flip == 1, frame);
        maps.entry(name)
            .or_default()
            .add(delta, cpu, flip == 1, frame);
    }
    if cold.ticks != expected || leg != loads.last_key_value().map(|(&k, _)| k) {
        return Err("tick log does not cover this journey".into());
    }
    let mut result = format!("{HEADER}\n");
    cold.emit("cold", &mut result);
    all.emit("legs", &mut result);
    for (name, mut values) in maps {
        values.emit(name, &mut result);
    }
    Ok(result)
}
fn run() -> Result<String, String> {
    let mut args = std::env::args_os().skip(1);
    let usage = "usage: frame-times RUN_DIRECTORY";
    let dir = PathBuf::from(args.next().ok_or(usage)?);
    if args.next().is_some() {
        return Err(usage.into());
    }
    let gate =
        std::fs::read_to_string(dir.join("gate.log")).map_err(|e| format!("gate.log {e}"))?;
    let ticks = File::open(dir.join("tick.csv")).map_err(|e| format!("tick.csv {e}"))?;
    report(&gate, BufReader::new(ticks))
}
fn main() -> ExitCode {
    match run() {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const COLUMNS: &str = "boot,tick,step,bus_cycles,cycle_delta,cpu_delta,flipped,X,Z,Y,YAW,SIM\n";
    const JOURNEY:&str="[gate] tick 0 step 1 c0a0 loads\nPASS demo 1 checks: 1 pass, 0 fail | 3 ticks (0 s emulated)\n  PASS demo/check\n";
    const ROWS:&str="1,1,1,100,100,40,1,10,20,30,0,1\n1,2,2,200,100,40,0,10,20,30,0,2\n1,3,3,300,100,40,1,10,20,30,1,3\n";
    fn read(log: &str, rows: &str) -> Result<String, String> {
        report(log, format!("{COLUMNS}{rows}").as_bytes())
    }
    fn fields<'a>(s: &'a str, map: &str) -> Vec<&'a str> {
        s.lines()
            .find(|line| line.split('\t').next() == Some(map))
            .unwrap()
            .split('\t')
            .collect()
    }
    #[test]
    fn yaw_only_counts_with_every_tick_since_the_last_flip() {
        let text = read(JOURNEY, ROWS).unwrap();
        let c = fields(&text, "c0a0");
        assert_eq!(&c[1..5], &["3", "300", "120", "2"]);
        assert_eq!(&c[6..8], &["1", "200"]);
        assert_eq!(c[11], "3");
    }
    #[test]
    fn moving_requires_changed_pose_and_forward_game_time() {
        for row in ["0,3", "65536,3", "1,1", "1,0", "1,65537"] {
            let text = read(JOURNEY, &ROWS.replace("1,3\n", &format!("{row}\n"))).unwrap();
            assert_eq!(fields(&text, "legs")[6], "0");
        }
    }
    #[test]
    fn room_changes_never_generate_a_motion_interval_even_on_return() {
        for map in ["c0a0", "c0a0a"] {
            let log = format!("[gate] tick 1 step 2 {map} loads\n{JOURNEY}");
            let text = read(&log, ROWS).unwrap();
            assert_eq!(fields(&text, "legs")[6], "0");
            assert_eq!(fields(&text, map)[1], if map == "c0a0" { "3" } else { "2" });
        }
    }
    #[test]
    fn startup_belongs_only_to_cold_total() {
        let text = read(&JOURNEY.replace("step 1", "step 2"), ROWS).unwrap();
        assert_eq!(fields(&text, "cold")[1], "3");
        assert_eq!(fields(&text, "legs")[1], "2");
    }
    #[test]
    fn missing_or_repeated_headers_fail() {
        for h in [COLUMNS.replace(",Z,", ","), COLUMNS.replace(",Z,", ",Z,Z,")] {
            assert!(report(JOURNEY, format!("{h}{ROWS}").as_bytes()).is_err());
        }
    }
    #[test]
    fn rejected_incomplete_or_unrelated_runs_do_not_produce_scores() {
        for log in [
            JOURNEY.replace("3 ticks", "4 ticks"),
            JOURNEY.repeat(2),
            JOURNEY.replace("PASS", "FAIL"),
            JOURNEY.replace("0 fail", "1 fail"),
            JOURNEY.replace("loads", "other"),
        ] {
            assert!(read(&log, ROWS).is_err());
        }
        for rows in [
            ROWS.replace("1,2,2", "1,1,2"),
            ROWS.replace("100,100", "101,100"),
            ROWS.replace("1,3,3", "2,3,3"),
        ] {
            assert!(read(JOURNEY, &rows).is_err());
        }
    }
    #[test]
    fn nearest_rank_p95_and_hitch_share_are_weighted_correctly() {
        let mut stats = Stats::default();
        for tick in 1..=18 {
            stats.add(HZ / 20, 0, true, Some((HZ / 20, tick)));
        }
        stats.add(HZ / 5, 0, true, Some((HZ / 5, 19)));
        stats.add(HZ / 2, 0, true, Some((HZ / 2, 20)));
        let mut s = String::new();
        stats.emit("test", &mut s);
        let c = fields(&s, "test");
        assert_eq!(
            &c[9..],
            &["200.0", "500.0", "20", "90.00", "2", "43.75", "1"]
        );
    }
}
