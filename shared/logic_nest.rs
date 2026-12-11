//! How deep map logic may nest on the call stack.
//!
//! A map-logic step is one `logic_use_entity` (an entity used) or one `shatter_breakable` (a
//! breakable breaking). The original game (dlls/subs.cpp FireTargets, buttons.cpp
//! CMultiSource::Use, explode.cpp CEnvExplosion::Use, func_break.cpp CBreakable::Die) runs every
//! zero-delay chain straight through on the stack, depth first, with no limit, blasts included.
//! The port's stack is a fixed reserve, so a step opens only while the stack pointer is above a
//! floor: a step that would open below it is dropped and counted (`HLPSX_LOGIC_NEST_DROPS`).
//!
//! The floor is not a constant. After every link hl-build reads the ELF's frames
//! (`stack_static`), takes the depth `G` that leaves one more step and everything a step can
//! call inside the stack reserve with its margin, and writes `main`'s entry SP minus `G` into
//! the image's `HLPSX_LOGIC_STACK_FLOOR` word. The cook lists every map's deepest chains
//! (hl-bsp `logic_nest`), and the build fails if one of them, priced with the same frames,
//! would reach `G`: no shipped map drops a step. Chains are priced hop by hop between the gates
//! and the blast node (`LOGIC_BLAST_NODE`).

/// The steps whose entry checks the floor (v0-mangled identifiers, length-prefixed).
pub const LOGIC_NEST_GATES: [&str; 2] = ["16logic_use_entity", "17shatter_breakable"];

/// A blast (`radius_damage`), the third node chains are priced through. Its monster and player
/// pass reaches no gate (checked: such a path would price into the edges). It
/// is no gate (nothing is dropped there), but every chain that a blast continues passes it: a
/// breakable the blast breaks (`shatter_breakable`) or a func_guntarget it kills, which fires its
/// targets (`logic_fire_targets`, then `logic_use_entity`). Pricing the hops into and out of it
/// on their own keeps a relay fire from being priced at the length of a blast's path.
pub const LOGIC_BLAST_NODE: &str = "13radius_damage";

/// The linked word holding the floor's address. The image carries `u32::MAX` until hl-build
/// writes it, so an image the build never priced drops every step instead of running unguarded.
pub const LOGIC_STACK_FLOOR_SYMBOL: &str = "HLPSX_LOGIC_STACK_FLOOR";
