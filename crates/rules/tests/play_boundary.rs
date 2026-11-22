use benchss_rules::{Game, Move, PieceLetter, Position, RuleSet, Square};

const VARIANT: &str = r#"{
  "name": "boundary",
  "pieces": [
    { "letter": "a", "name": "Archbishop", "betza": "BN" },
    { "letter": "c", "name": "Cannon", "betza": "mRcpR" },
    { "letter": "x", "name": "Lame dabbaba", "betza": "nD" }
  ],
  "start_fen": "rnabkbcr/pppppppp/8/8/8/8/PPPPPPPP/RNABKBCR w KQkq - 0 1",
  "promotion": ["q", "r", "b", "n", "a", "c"]
}"#;

fn assert_play_matches_legal_moves(position: &Position) {
    let legal = position.legal_moves();
    let promotions: Vec<Option<PieceLetter>> = std::iter::once(None)
        .chain("qrbnkpac".chars().map(PieceLetter::new))
        .collect();
    for from in Square::all() {
        for to in Square::all() {
            for &promotion in &promotions {
                let mv = Move {
                    from,
                    to,
                    promotion,
                };
                assert_eq!(
                    position.play(mv).is_ok(),
                    legal.contains(&mv),
                    "{mv} in {}",
                    position.to_fen()
                );
            }
        }
    }
}

fn walk(start: Position, games: u64, plies: usize) {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    for _ in 0..games {
        let mut game = Game::new(start.clone());
        for _ in 0..plies {
            assert_play_matches_legal_moves(game.position());
            if game.outcome().is_some() {
                break;
            }
            let legal = game.position().legal_moves();
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let mv = legal[(state % legal.len() as u64) as usize];
            game.play(mv).unwrap();
        }
    }
}

#[test]
fn play_accepts_exactly_the_legal_moves_in_random_games() {
    walk(RuleSet::standard().start(), 4, 40);
    walk(RuleSet::from_json(VARIANT).unwrap().start(), 4, 40);
}

#[test]
fn play_rejects_illegal_castling_and_pinned_moves() {
    let standard = RuleSet::standard();
    let variant = RuleSet::from_json(VARIANT).unwrap();
    let cases = [
        (&standard, "r3k2r/8/8/8/4r3/8/8/R3K2R w KQkq - 0 1"),
        (&standard, "r3k2r/8/8/8/5r2/8/8/R3K2R w KQkq - 0 1"),
        (&standard, "r3k2r/8/8/8/3r4/8/8/R3K2R w KQkq - 0 1"),
        (&standard, "r3k2r/8/8/8/6r1/8/8/R3K2R w KQkq - 0 1"),
        (&standard, "4k3/8/8/8/4r3/8/4B3/4K3 w - - 0 1"),
        (&standard, "8/8/8/8/k2Pp2R/8/8/4K3 b - d3 0 1"),
        (&standard, "4k3/P7/8/8/8/8/7p/4K3 w - - 0 1"),
        (&variant, "4k3/8/8/8/8/8/8/R3Kx2 w Q - 0 1"),
        (&variant, "4k3/8/8/4c3/8/4P3/8/4K3 w - - 0 1"),
    ];
    for (rules, fen) in cases {
        assert_play_matches_legal_moves(&Position::from_fen(rules, fen).unwrap());
    }
    let through_check =
        Position::from_fen(&standard, "r3k2r/8/8/8/5r2/8/8/R3K2R w KQkq - 0 1").unwrap();
    assert!(through_check.play("e1g1".parse().unwrap()).is_err());
    assert!(through_check.play("e1c1".parse().unwrap()).is_ok());
    let in_check = Position::from_fen(&standard, "r3k2r/8/8/8/4r3/8/8/R3K2R w KQkq - 0 1").unwrap();
    assert!(in_check.play("e1g1".parse().unwrap()).is_err());
    assert!(in_check.play("e1c1".parse().unwrap()).is_err());
}
