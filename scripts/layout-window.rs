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
}
