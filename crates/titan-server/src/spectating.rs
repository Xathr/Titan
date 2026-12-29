//! Spectators who see through somebody else's eyes (`ServerPlayer.setCamera`).

use crate::players::PlayerSlot;
use crate::script::select::{Being, Who};
use crate::state::Shared;

/// Whether an entity can be pointed at (`Entity.isPickable`).
fn pointed_at(b: &Being) -> bool {
    match b.who {
        Who::Player => b.mode != 3,
        Who::Creature => true,
        Who::Marker => false,
        Who::Prop | Who::Thing => {
            matches!(b.kind, "item_frame" | "glow_item_frame" | "painting" | "leash_knot" | "end_crystal" | "armor_stand" | "mannequin" | "tnt" | "falling_block" | "interaction" | "shulker_bullet" | "fireball" | "minecart")
                || ["_minecart", "_boat", "_raft"].iter().any(|end| b.kind.ends_with(end))
        }
    }
}

/// A spectator clicked on something: they see with its eyes if it is near enough.
pub fn look_through(shared: &Shared, slot: &PlayerSlot<'_>, id: i32) {
    let Some(b) = crate::script::select::one_with(shared, id).filter(|b| b.uuid != slot.uuid() && pointed_at(b)) else { return };
    let (x, y, z) = slot.position();
    let eye = (x, y + 1.62, z);
    let off = |at: f64, lo: f64, hi: f64| (lo - at).max(at - hi).max(0.0);
    let wide = b.size.0 / 2.0;
    let far = off(eye.0, b.pos.0 - wide, b.pos.0 + wide).powi(2) + off(eye.1, b.pos.1, b.pos.1 + b.size.1).powi(2) + off(eye.2, b.pos.2 - wide, b.pos.2 + wide).powi(2);
    if far < (slot.attribute("entity_interaction_range") + 3.0).powi(2) && !crate::happen::tell(crate::happen::Of::Spectate, || about![slot.uuid(), id]).no() {
        shared.players.teleport(slot.name(), b.pos);
        shared.players.look_through(slot.uuid(), Some(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spectator_borrows_eyes_and_gets_their_own_back() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let who = shared.players.everyone()[0].0;
        assert_eq!(shared.players.camera_of(who), None);
        shared.players.look_through(who, Some(77));
        assert_eq!(shared.players.camera_of(who), Some(77));
        shared.players.look_through(who, None);
        assert_eq!(shared.players.camera_of(who), None);
        let cow = Being::bare(Who::Creature, 1, uuid::Uuid::nil(), "cow", (0.0, 0.0, 0.0), 0);
        let arrow = Being::bare(Who::Thing, 1, uuid::Uuid::nil(), "arrow", (0.0, 0.0, 0.0), 0);
        let cart = Being::bare(Who::Thing, 1, uuid::Uuid::nil(), "hopper_minecart", (0.0, 0.0, 0.0), 0);
        assert!(pointed_at(&cow) && !pointed_at(&arrow) && pointed_at(&cart));
    }
}
