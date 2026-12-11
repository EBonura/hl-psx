//! How many BSP nodes a trace walk may descend: the game fails a walk open past this depth and
//! keeps its open levels in an array of `MAX_TRACE_DEPTH + 1` (game/src/phys.rs), and the cook
//! refuses a map with a deeper clip hull or render node tree (hl-bsp `trace_depth_check`). The
//! deepest shipped walk is c2a4a's hull 1, 84 nodes; the render trees reach 63.

pub const MAX_TRACE_DEPTH: u8 = 84;
