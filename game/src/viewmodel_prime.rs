//! Disc planner and loader agree on which rooms get an extra viewmodel in
//! their local cluster. During Unforeseen Consequences the crowbar and Glock
//! are the first two weapons. The Glock already starts in the live slot.
//! Keep the general-purpose cache free for the larger arsenal after c1a1*.
pub const CROWBAR_WM: usize = 4;

pub const fn prime_crowbar(room: u32) -> bool {
    matches!(room, 12..=17)
}
