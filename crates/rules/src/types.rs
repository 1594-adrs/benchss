use std::fmt;
use std::str::FromStr;

/// Side of a piece or of the player to move; serializes as `"White"` or `"Black"`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub enum Color {
    /// The side that moves first.
    White,
    /// The side that moves second.
    Black,
}

impl Color {
    pub(crate) fn opposite(self) -> Color {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }
}

/// Lowercase letter `a`-`z` naming a piece type, regardless of its color.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PieceLetter(u8);

impl PieceLetter {
    /// Letter for `c`, or `None` unless `c` is in `a`-`z`.
    pub fn new(c: char) -> Option<PieceLetter> {
        c.is_ascii_lowercase().then_some(PieceLetter(c as u8))
    }

    /// The lowercase letter.
    pub fn to_char(self) -> char {
        char::from(self.0)
    }

    pub(crate) fn index(self) -> usize {
        usize::from(self.0 - b'a')
    }
}

/// A piece of a given color and type.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Piece {
    /// Owner of the piece.
    pub color: Color,
    /// Type of the piece.
    pub letter: PieceLetter,
}

impl Piece {
    /// The FEN character: uppercase for white, lowercase for black.
    pub fn to_char(self) -> char {
        match self.color {
            Color::White => self.letter.to_char().to_ascii_uppercase(),
            Color::Black => self.letter.to_char(),
        }
    }
}

/// One of the 64 board squares; `a1` is index 0 and `h8` is index 63.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Square(pub(crate) u8);

impl Square {
    /// Square at zero-based `file` (0 = a) and `rank` (0 = rank 1); `None` if either is 8 or more.
    pub fn new(file: u8, rank: u8) -> Option<Square> {
        (file < 8 && rank < 8).then(|| Square(rank * 8 + file))
    }

    /// Zero-based file: 0 for `a` through 7 for `h`.
    pub fn file(self) -> u8 {
        self.0 % 8
    }

    /// Zero-based rank: 0 for rank 1 through 7 for rank 8.
    pub fn rank(self) -> u8 {
        self.0 / 8
    }

    /// All 64 squares in index order: a1, b1, …, h1, a2, …, h8.
    pub fn all() -> impl Iterator<Item = Square> {
        (0..64).map(Square)
    }

    pub(crate) fn index(self) -> usize {
        usize::from(self.0)
    }

    fn from_ascii(file: u8, rank: u8) -> Option<Square> {
        match (file, rank) {
            (b'a'..=b'h', b'1'..=b'8') => Square::new(file - b'a', rank - b'1'),
            _ => None,
        }
    }
}

impl fmt::Display for Square {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{}",
            char::from(b'a' + self.file()),
            char::from(b'1' + self.rank())
        )
    }
}

/// Error returned when a string is not a UCI square such as `e4`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("invalid square: expected a file a-h followed by a rank 1-8, such as e4")]
pub struct ParseSquareError;

impl FromStr for Square {
    type Err = ParseSquareError;

    fn from_str(s: &str) -> Result<Square, ParseSquareError> {
        match s.as_bytes() {
            [file, rank] => Square::from_ascii(*file, *rank),
            _ => None,
        }
        .ok_or(ParseSquareError)
    }
}

/// A move in UCI terms; castling is the king's move, such as `e1g1`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Move {
    /// Origin square.
    pub from: Square,
    /// Destination square.
    pub to: Square,
    /// Piece type a pawn promotes to, if any.
    pub promotion: Option<PieceLetter>,
}

impl fmt::Display for Move {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.from, self.to)?;
        match self.promotion {
            Some(letter) => write!(f, "{}", letter.to_char()),
            None => Ok(()),
        }
    }
}

/// Error returned when a string is not a UCI move such as `e2e4` or `e7e8q`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("invalid move: expected UCI notation such as e2e4, or e7e8q with a lowercase promotion")]
pub struct ParseMoveError;

impl FromStr for Move {
    type Err = ParseMoveError;

    fn from_str(s: &str) -> Result<Move, ParseMoveError> {
        let (squares, promotion) = match s.as_bytes() {
            [a, b, c, d] => ([*a, *b, *c, *d], None),
            [a, b, c, d, p] => (
                [*a, *b, *c, *d],
                Some(PieceLetter::new(char::from(*p)).ok_or(ParseMoveError)?),
            ),
            _ => return Err(ParseMoveError),
        };
        let [from_file, from_rank, to_file, to_rank] = squares;
        Ok(Move {
            from: Square::from_ascii(from_file, from_rank).ok_or(ParseMoveError)?,
            to: Square::from_ascii(to_file, to_rank).ok_or(ParseMoveError)?,
            promotion,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_squares_round_trip() {
        let squares: Vec<Square> = Square::all().collect();
        assert_eq!(squares.len(), 64);
        assert_eq!(squares.iter().collect::<HashSet<_>>().len(), 64);
        for sq in squares {
            assert_eq!(sq.to_string().parse::<Square>(), Ok(sq));
            assert_eq!(Square::new(sq.file(), sq.rank()), Some(sq));
        }
    }

    #[test]
    fn square_coordinates() {
        assert_eq!(Square::new(0, 0).map(|s| s.to_string()), Some("a1".into()));
        assert_eq!(Square::new(7, 7).map(|s| s.to_string()), Some("h8".into()));
        assert_eq!("e2".parse::<Square>(), Ok(Square::new(4, 1).unwrap()));
        assert_eq!(Square::new(8, 0), None);
        assert_eq!(Square::new(0, 8), None);
        assert_eq!(Square::new(255, 255), None);
    }

    #[test]
    fn invalid_squares() {
        for s in ["", "e", "e9", "e0", "i1", "E2", "e22", " e2", "é", "2e"] {
            assert_eq!(s.parse::<Square>(), Err(ParseSquareError), "{s:?}");
        }
    }

    #[test]
    fn moves_round_trip() {
        for from in Square::all() {
            for to in Square::all() {
                let plain = Move {
                    from,
                    to,
                    promotion: None,
                };
                assert_eq!(plain.to_string().parse::<Move>(), Ok(plain));
                let promo = Move {
                    promotion: PieceLetter::new('a'),
                    ..plain
                };
                assert_eq!(promo.to_string().parse::<Move>(), Ok(promo));
            }
        }
    }

    #[test]
    fn move_notation() {
        let mv: Move = "e7e8q".parse().unwrap();
        assert_eq!(mv.from, Square::new(4, 6).unwrap());
        assert_eq!(mv.to, Square::new(4, 7).unwrap());
        assert_eq!(mv.promotion, PieceLetter::new('q'));
        assert_eq!(mv.to_string(), "e7e8q");
        let mv: Move = "e2e4".parse().unwrap();
        assert_eq!(mv.promotion, None);
        assert_eq!(mv.to_string(), "e2e4");
    }

    #[test]
    fn invalid_moves() {
        for s in [
            "", "e2", "e9e4", "e7e8Q", "e2e4qq", "e2e4 ", " e2e4", "e7e81", "aé4", "e7e8é", "i2e4",
        ] {
            assert_eq!(s.parse::<Move>(), Err(ParseMoveError), "{s:?}");
        }
    }

    #[test]
    fn piece_letter_is_lowercase_ascii() {
        assert_eq!(PieceLetter::new('z').map(PieceLetter::to_char), Some('z'));
        assert_eq!(PieceLetter::new('Q'), None);
        assert_eq!(PieceLetter::new('1'), None);
        assert_eq!(PieceLetter::new('é'), None);
    }
}
