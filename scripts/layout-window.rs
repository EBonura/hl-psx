//! Resolve a menu selection into the actual overlay window and the address
//! and expected value of its cooked header ID. Built once per collection.
//! Run tests with `rustc -O --edition 2021 --test scripts/layout-window.rs`
//! so host builds inline the catalog's console-only overlay code.
#[allow(dead_code)]
#[path = "../game/src/map_catalog.rs"]
mod catalog;
#[allow(dead_code)]
#[path = "../shared/kits.rs"]
mod kits;

fn window(index: usize) -> Result<(&'static str, usize, u32), String> {
    let room = *catalog::PLAY_ORDER
        .get(index)
        .ok_or_else(|| format!("unknown play position {index}"))?;
    let map = catalog::MAPS[usize::from(room)];
    let set = kits::kits_of_map(include_str!("../game/kits.txt"), map)?;
    let id = include_str!("../tests/chain/map-ids.txt")
        .lines()
        .find_map(|line| {
            let mut fields = line.split_whitespace();
            if fields.next()? != map {
                return None;
            }
            fields.next()?.parse::<u32>().ok()
        })
        .ok_or_else(|| format!("missing map ID for {map}"))?;
    Ok((map, kits::reserve_bytes(set) + 4, id))
}

fn main() -> Result<(), String> {
    for index in 0..catalog::PLAY_ORDER.len() {
        let (map, offset, id) = window(index)?;
        println!("{index} {map} {offset} {id}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_selections_resolve_to_their_playable_maps() {
        assert_eq!(window(3).unwrap().0, "c0a0c");
        assert_eq!(window(15).unwrap().0, "c1a1b");
        assert_eq!(window(11).unwrap().0, "c1a0c");
        assert_eq!(window(88).unwrap().0, "c4a1a");
        for index in 0..catalog::PLAY_ORDER.len() {
            let (map, _, _) = window(index).unwrap();
            assert_eq!(
                catalog::play_rank(catalog::MAPS.iter().position(|&name| name == map).unwrap()),
                index
            );
        }
        assert!(window(catalog::PLAY_ORDER.len()).is_err());
    }

    fn score(extra: &[&str], csv: &str) -> Option<String> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut awk = Command::new("awk")
            .args(["-F,", "-v", "score=test"])
            .args(extra)
            .arg(include_str!("layout-check.awk"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        awk.stdin.take().unwrap().write_all(csv.as_bytes()).unwrap();
        let result = awk.wait_with_output().unwrap();
        result
            .status
            .success()
            .then(|| String::from_utf8(result.stdout).unwrap())
    }

    #[test]
    fn hazard_requires_full_tick_coverage_even_when_a_tick_spans_polls() {
        let args = ["-v", "from=1200", "-v", "to=1203"];
        let csv = "tick,polls,cycle_delta,flipped\n1,1199,10,0\n2,1201,564480,1\n3,1202,564480,0\n4,1204,10,0\n";
        assert_eq!(score(&args, csv).as_deref(), Some("test 30.000\n"));
        for missing in ["1,1199,10,0\n", "3,1202,564480,0\n", "4,1204,10,0\n"] {
            assert_eq!(score(&args, &csv.replace(missing, "")), None);
        }
    }

    #[test]
    fn menu_requires_the_expected_room_during_the_anchored_window() {
        use std::fmt::Write;
        let args = [
            "-v",
            "from=139",
            "-v",
            "to=1139",
            "-v",
            "anchor=ram_1",
            "-v",
            "ids=0x2=7222",
        ];
        let mut csv = String::from(
            "route_tick,port1_polls,bus_cycle_delta,display_start_changed,ram_1,ram_2\n",
        );
        for tick in 100..=1240 {
            writeln!(csv, "{tick},{tick},564480,1,1,7222").unwrap();
        }
        assert_eq!(score(&args, &csv).as_deref(), Some("test 60.000\n"));
        assert_eq!(
            score(
                &args,
                &csv.replace("1239,1239,564480,1,1,7222", "1239,1239,564480,1,1,8133")
            ),
            None
        );
        assert_eq!(score(&args, &csv.replace(",1,7222", ",0,7222")), None);
    }
}
