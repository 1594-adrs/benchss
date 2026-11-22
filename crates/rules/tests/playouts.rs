use std::collections::BTreeMap;
use std::sync::Arc;

use benchss_rules::{Game, Move, Position, RuleSet, Square};

const MAX_PLIES: usize = 300;

const VARIANT: &str = r#"{
  "name": "playout",
  "pieces": [
    { "letter": "a", "name": "Archbishop", "betza": "BN" },
    { "letter": "c", "name": "Cannon", "betza": "mRcpR" },
    { "letter": "h", "name": "Horse", "betza": "nN" },
    { "letter": "g", "name": "Grasshopper", "betza": "gRgB" },
    { "letter": "e", "name": "Lefty", "betza": "lNrF" }
  ],
  "start_fen": "rhcgkaer/pppppppp/8/8/8/8/PPPPPPPP/RHCGKAER w KQkq - 0 1",
  "promotion": ["q", "a", "c", "h", "g", "e"]
}"#;

struct XorShift(u64);

impl XorShift {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

fn check_position(rules: &Arc<RuleSet>, pos: &Position) {
    let fen = pos.to_fen();
    assert_eq!(Position::from_fen(rules, &fen).unwrap().to_fen(), fen);
    let moves = pos.legal_moves();
    let opponent_king = Square::all().find(|&sq| {
        pos.piece_at(sq)
            .is_some_and(|p| p.color != pos.side_to_move() && p.letter.to_char() == 'k')
    });
    assert!(
        moves.iter().all(|mv| Some(mv.to) != opponent_king),
        "{fen}: the side that just moved left its king attacked"
    );
    for mv in moves {
        assert_eq!(mv.to_string().parse::<Move>(), Ok(mv), "{fen}");
        let next = pos.play(mv).unwrap().to_fen();
        if let Err(e) = Position::from_fen(rules, &next) {
            panic!("{fen} {mv} leads to {next}: {e}");
        }
    }
}

fn play_random_games(rules: &Arc<RuleSet>, games: usize, seed: u64) -> BTreeMap<String, usize> {
    let mut rng = XorShift(seed);
    let mut endings = BTreeMap::new();
    for _ in 0..games {
        let mut game = Game::new(rules.start());
        let outcome = loop {
            check_position(rules, game.position());
            if let Some(outcome) = game.outcome() {
                break format!("{outcome:?}");
            }
            if game.moves().len() == MAX_PLIES {
                break "unfinished".to_string();
            }
            let moves = game.position().legal_moves();
            game.play(moves[rng.below(moves.len())]).unwrap();
        };
        *endings.entry(outcome).or_insert(0) += 1;
    }
    endings
}

#[test]
fn random_standard_games_keep_invariants() {
    let endings = play_random_games(&RuleSet::standard(), 500, 0x9E37_79B9_7F4A_7C15);
    eprintln!("standard endings: {endings:?}");
    assert_eq!(endings.values().sum::<usize>(), 500);
}

#[test]
fn random_variant_games_keep_invariants() {
    let endings = play_random_games(
        &RuleSet::from_json(VARIANT).unwrap(),
        500,
        0xD1B5_4A32_D192_ED03,
    );
    eprintln!("variant endings: {endings:?}");
    assert_eq!(endings.values().sum::<usize>(), 500);
}
