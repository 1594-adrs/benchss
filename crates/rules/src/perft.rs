use crate::position::Position;

/// Number of leaf nodes of the legal move tree `depth` plies deep; 1 at depth 0.
///
/// A testing tool: `depth` is trusted input and the recursion is not bounded.
pub fn perft(pos: &Position, depth: u32) -> u64 {
    match depth {
        0 => 1,
        1 => pos.legal_moves().len() as u64,
        _ => pos
            .legal_moves()
            .into_iter()
            .map(|mv| perft(&pos.apply(mv), depth - 1))
            .sum(),
    }
}
