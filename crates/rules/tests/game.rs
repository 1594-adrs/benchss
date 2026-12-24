use benchss_rules::{Color, Game, Move, Outcome, PlayError, Position, RuleSet};

fn game(fen: &str) -> Game {
    Game::new(Position::from_fen(&RuleSet::standard(), fen).unwrap())
}

fn play(game: &mut Game, moves: &str) {
    for mv in moves.split_whitespace() {
        game.play(mv.parse().unwrap()).unwrap();
    }
}

#[test]
fn checkmate() {
    let mut g = Game::new(RuleSet::standard().start());
    play(&mut g, "f2f3 e7e5 g2g4");
    assert_eq!(g.outcome(), None);
    play(&mut g, "d8h4");
    assert_eq!(
        g.outcome(),
        Some(Outcome::Checkmate {
            winner: Color::Black
        })
    );
    assert_eq!(g.moves().len(), 4);
    assert_eq!(g.start().to_fen(), RuleSet::standard().start().to_fen());
}

#[test]
fn stalemate() {
    let mut g = game("7k/8/6K1/8/8/8/5Q2/8 w - - 0 1");
    play(&mut g, "f2f7");
    assert_eq!(g.outcome(), Some(Outcome::Stalemate));
}

#[test]
fn insufficient_material() {
    let mut g = game("4k3/8/8/8/8/8/3r4/4K3 w - - 0 1");
    assert_eq!(g.outcome(), None);
    play(&mut g, "e1d2");
    assert_eq!(g.outcome(), Some(Outcome::InsufficientMaterial));
    for fen in [
        "4k3/8/8/8/8/8/8/4KN2 w - - 0 1",
        "4kb2/8/8/8/8/8/8/2B1K3 w - - 0 1",
    ] {
        assert_eq!(
            game(fen).outcome(),
            Some(Outcome::InsufficientMaterial),
            "{fen}"
        );
    }
    for fen in [
        "2b1k3/8/8/8/8/8/8/2B1K3 w - - 0 1",
        "4k3/8/8/8/8/8/8/2BBK3 w - - 0 1",
        "4k3/8/8/8/8/8/P7/4K3 w - - 0 1",
        "4k3/8/8/8/8/8/8/3RK3 w - - 0 1",
    ] {
        assert_eq!(game(fen).outcome(), None, "{fen}");
    }
}

#[test]
fn custom_piece_is_never_insufficient_material() {
    let json = r#"{"name": "v", "pieces": [{"letter": "w", "name": "Wazir", "betza": "W"}],
        "start_fen": "4k3/8/8/8/8/8/8/3WK3 w - - 0 1"}"#;
    let rules = RuleSet::from_json(json).unwrap();
    assert_eq!(Game::new(rules.start()).outcome(), None);
}

#[test]
fn repetition_counts_the_start_position() {
    let mut g = Game::new(RuleSet::standard().start());
    play(&mut g, "g1f3 g8f6 f3g1 f6g8");
    assert_eq!(g.outcome(), None);
    play(&mut g, "g1f3 g8f6 f3g1");
    assert_eq!(g.outcome(), None);
    play(&mut g, "f6g8");
    assert_eq!(g.outcome(), Some(Outcome::Repetition));
}

#[test]
fn fifty_moves() {
    let mut g = game("4k3/8/8/8/8/8/8/R3K3 w - - 99 60");
    assert_eq!(g.outcome(), None);
    play(&mut g, "a1a2");
    assert_eq!(g.outcome(), Some(Outcome::FiftyMoves));
}

#[test]
fn checkmate_on_half_move_100_beats_fifty_moves() {
    let mut g = game("k7/8/1K6/8/8/8/8/7R w - - 99 60");
    play(&mut g, "h1h8");
    assert_eq!(
        g.outcome(),
        Some(Outcome::Checkmate {
            winner: Color::White
        })
    );
}

#[test]
fn castling_rights_tell_repeated_positions_apart() {
    let mut g = game("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1");
    let cycle = "h1g1 h8g8 g1h1 g8h8";
    play(&mut g, cycle);
    play(&mut g, cycle);
    assert_eq!(g.outcome(), None);
    play(&mut g, "h1g1 h8g8");
    assert_eq!(g.outcome(), Some(Outcome::Repetition));
}

#[test]
fn a_legal_en_passant_capture_tells_repeated_positions_apart() {
    let mut g = game("4k1n1/8/8/8/3p4/8/4P3/4K1N1 w - - 0 1");
    let cycle = "g8f6 g1f3 f6g8 f3g1";
    play(&mut g, "e2e4");
    play(&mut g, cycle);
    play(&mut g, cycle);
    assert_eq!(g.outcome(), None);
    play(&mut g, "g8f6");
    assert_eq!(g.outcome(), Some(Outcome::Repetition));
}

#[test]
fn an_illegal_en_passant_capture_does_not_tell_positions_apart() {
    // The rook on d1 pins the only pawn that could capture on e3.
    let mut g = game("3k2n1/8/8/8/3p4/8/4P3/3RK1N1 w - - 0 1");
    let cycle = "g8f6 g1f3 f6g8 f3g1";
    play(&mut g, "e2e4");
    play(&mut g, cycle);
    assert_eq!(g.outcome(), None);
    play(&mut g, cycle);
    assert_eq!(g.outcome(), Some(Outcome::Repetition));
}

#[test]
fn a_capture_restarts_the_fifty_moves() {
    let mut g = game("4k3/8/8/8/8/8/r7/R3K3 w - - 99 60");
    play(&mut g, "a1a2");
    assert_eq!(g.outcome(), None);
    assert!(g.position().to_fen().ends_with(" 0 60"));
}

#[test]
fn repetition_comes_before_fifty_moves() {
    let mut g = game("4k3/8/8/8/8/8/8/R3K3 w - - 92 60");
    let cycle = "a1a2 e8e7 a2a1 e7e8";
    play(&mut g, cycle);
    play(&mut g, cycle);
    assert!(g.position().to_fen().ends_with(" 100 64"));
    assert_eq!(g.outcome(), Some(Outcome::Repetition));
}

#[test]
fn rejects_moves_after_the_end_and_illegal_moves() {
    let mut g = Game::new(RuleSet::standard().start());
    let illegal: Move = "e2e5".parse().unwrap();
    assert_eq!(g.play(illegal), Err(PlayError::Illegal(illegal)));
    assert!(g.moves().is_empty());
    play(&mut g, "f2f3 e7e5 g2g4 d8h4");
    assert_eq!(g.play("a2a3".parse().unwrap()), Err(PlayError::GameOver));
    assert_eq!(g.moves().len(), 4);
}

#[test]
fn clone_simulates_without_touching_the_original() {
    let g = Game::new(RuleSet::standard().start());
    let mut sim = g.clone();
    play(&mut sim, "e2e4");
    assert!(g.moves().is_empty());
    assert_eq!(sim.position().side_to_move(), Color::Black);
}
