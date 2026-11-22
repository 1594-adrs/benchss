use benchss_rules::{Color, FenError, Position, RuleSet, Square};

const FULL: [&str; 7] = [
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
    "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
    "r2q1rk1/pP1p2pp/Q4n2/bbp1p3/Np6/1B3NBn/pPPP1PPP/R3K2R b KQ - 0 1",
    "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
    "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
    "rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3",
];

fn fen(text: &str) -> Result<Position, FenError> {
    Position::from_fen(&RuleSet::standard(), text)
}

#[test]
fn round_trips_reference_positions() {
    for text in FULL {
        assert_eq!(fen(text).unwrap().to_fen(), text);
    }
}

#[test]
fn missing_counters_default_to_zero_and_one() {
    let kiwipete = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq -";
    assert_eq!(
        fen(kiwipete).unwrap().to_fen(),
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1"
    );
    assert_eq!(
        fen("4k3/8/8/8/8/8/8/4K3 b - - 7").unwrap().to_fen(),
        "4k3/8/8/8/8/8/8/4K3 b - - 7 1"
    );
}

#[test]
fn en_passant_written_only_when_capture_is_legal() {
    let no_capturer = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";
    assert_eq!(
        fen(no_capturer).unwrap().to_fen(),
        "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"
    );
    let pinned = "8/8/8/K2pP2r/8/8/8/7k w - d6 0 1";
    assert_eq!(
        fen(pinned).unwrap().to_fen(),
        "8/8/8/K2pP2r/8/8/8/7k w - - 0 1"
    );
    let out = fen(&fen(no_capturer).unwrap().to_fen()).unwrap().to_fen();
    assert_eq!(fen(&out).unwrap().to_fen(), out);
}

#[test]
fn play_returns_new_position_and_keeps_original() {
    let start = RuleSet::standard().start();
    let after = start.play("e2e4".parse().unwrap()).unwrap();
    assert_eq!(
        after.to_fen(),
        "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"
    );
    assert_eq!(after.side_to_move(), Color::Black);
    assert_eq!(start.side_to_move(), Color::White);
    assert_eq!(start.piece_at(Square::new(4, 3).unwrap()), None);
    assert!(after.piece_at(Square::new(4, 3).unwrap()).is_some());
    assert!(start.play("e2e5".parse().unwrap()).is_err());
}

#[test]
fn rejects_each_invalid_rule() {
    let cases = [
        ("8/8/8 w", FenError::FieldCount(2)),
        ("4k3/8/8/8/8/8/8/4K3 w - - 0 1 x", FenError::FieldCount(7)),
        ("4k3/8/8/8/8/8/4K3 w - - 0 1", FenError::RankCount(7)),
        ("4k3/8/8/8/8/8/7/4K3 w - - 0 1", FenError::RankLength(2)),
        ("4k3/8/8/8/8/8/9/4K3 w - - 0 1", FenError::UnknownPiece('9')),
        (
            "4k3/8/8/8/8/8/ppppppppp/4K3 w - - 0 1",
            FenError::RankLength(2),
        ),
        (
            "4k3/8/8/8/8/8/8/4K2X w - - 0 1",
            FenError::UnknownPiece('X'),
        ),
        (
            "4k3/8/8/8/8/8/8/4K2a w - - 0 1",
            FenError::UnknownPiece('a'),
        ),
        (
            "4k3/8/8/8/8/8/8/4K3 x - - 0 1",
            FenError::SideToMove("x".into()),
        ),
        (
            "r3k2r/8/8/8/8/8/8/R3K2R w KK - 0 1",
            FenError::Castling("KK".into()),
        ),
        (
            "r3k2r/8/8/8/8/8/8/R3K2R w QK - 0 1",
            FenError::Castling("QK".into()),
        ),
        (
            "r3k2r/8/8/8/8/8/8/R3K2R w X - 0 1",
            FenError::Castling("X".into()),
        ),
        (
            "r3k2r/8/8/8/8/8/8/R3K1R1 w K - 0 1",
            FenError::CastlingWithoutPieces('K'),
        ),
        (
            "4k3/8/8/8/8/8/8/4K3 w q - 0 1",
            FenError::CastlingWithoutPieces('q'),
        ),
        (
            "r3k2r/8/8/8/8/8/8/R2K3R w K - 0 1",
            FenError::CastlingWithoutPieces('K'),
        ),
        (
            "4k3/8/8/8/8/8/8/4K3 w - e9 0 1",
            FenError::EnPassant("e9".into()),
        ),
        (
            "4k3/8/8/3pP3/8/8/8/4K3 w - d3 0 1",
            FenError::EnPassant("d3".into()),
        ),
        (
            "4k3/8/8/4P3/8/8/8/4K3 w - d6 0 1",
            FenError::EnPassant("d6".into()),
        ),
        (
            "4k3/3p4/8/3pP3/8/8/8/4K3 w - d6 0 1",
            FenError::EnPassant("d6".into()),
        ),
        (
            "4k3/8/3n4/3pP3/8/8/8/4K3 w - d6 0 1",
            FenError::EnPassant("d6".into()),
        ),
        (
            "4k3/8/8/8/8/8/8/4K3 w - - x 1",
            FenError::Counter("x".into()),
        ),
        (
            "4k3/8/8/8/8/8/8/4K3 w - - 0 -1",
            FenError::Counter("-1".into()),
        ),
        (
            "4k3/8/8/8/8/8/8/8 w - - 0 1",
            FenError::KingCount(Color::White),
        ),
        (
            "4k2k/8/8/8/8/8/8/4K3 w - - 0 1",
            FenError::KingCount(Color::Black),
        ),
        (
            "4k3/8/8/8/8/8/8/P3K3 w - - 0 1",
            FenError::PawnOnBackRank(Square::new(0, 0).unwrap()),
        ),
        (
            "4k2p/8/8/8/8/8/8/4K3 w - - 0 1",
            FenError::PawnOnBackRank(Square::new(7, 7).unwrap()),
        ),
        ("4k3/8/8/8/8/8/8/4R1K1 w - - 0 1", FenError::OpponentInCheck),
        ("4k3/8/8/8/8/8/8/4K3  w - - 0 1", FenError::FieldCount(7)),
        (" 4k3/8/8/8/8/8/8/4K3 w - - 0 1", FenError::FieldCount(7)),
        ("4k3/8/8/8/8/8/8/4K3 w - - 0 1 ", FenError::FieldCount(7)),
        ("4k3/8/8/8/8/8/8/4K3 w - - ", FenError::Counter("".into())),
        ("4k3/8/8/8/8/8/8/4K3 w  -", FenError::Castling("".into())),
        (
            "4k3/8/8/8/8/8/8/4K3\tw - - 0 1",
            FenError::UnknownPiece('\t'),
        ),
        (
            "4k3/8/8/8/8/8/8/4K3 w - - 0 1\n",
            FenError::Counter("1\n".into()),
        ),
        (
            "4k3/8/8/8/8/8/8/4K3 w - - +1 1",
            FenError::Counter("+1".into()),
        ),
        (
            "4k3/8/8/8/8/8/8/4K3 w - - 0 01",
            FenError::Counter("01".into()),
        ),
        (
            "4k3/8/8/8/8/8/8/4K3 w - - 00 1",
            FenError::Counter("00".into()),
        ),
        (
            "4k3/8/8/8/8/8/44/4K3 w - - 0 1",
            FenError::AdjacentDigits(2),
        ),
    ];
    for (text, error) in cases {
        assert_eq!(fen(text).unwrap_err(), error, "{text}");
    }
}

#[test]
fn custom_pieces_parse_in_their_variant() {
    let json = r#"{"name": "v", "pieces": [{"letter": "a", "name": "Archbishop", "betza": "BN"}],
        "start_fen": "4k3/8/8/8/8/8/8/4K2A w - - 0 1"}"#;
    let rules = RuleSet::from_json(json).unwrap();
    assert_eq!(rules.start().to_fen(), "4k3/8/8/8/8/8/8/4K2A w - - 0 1");
}
