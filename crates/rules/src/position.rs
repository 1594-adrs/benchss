use std::sync::Arc;

use thiserror::Error;

use crate::betza::{Kind, Step};
use crate::ruleset::RuleSet;
use crate::types::{Color, Move, Piece, PieceLetter, Square};

struct Castle {
    right: char,
    color: Color,
    king: Square,
    rook: Square,
    king_to: Square,
    rook_to: Square,
    empty: &'static [Square],
    transit: Square,
}

const CASTLES: [Castle; 4] = [
    Castle {
        right: 'K',
        color: Color::White,
        king: Square(4),
        rook: Square(7),
        king_to: Square(6),
        rook_to: Square(5),
        empty: &[Square(5), Square(6)],
        transit: Square(5),
    },
    Castle {
        right: 'Q',
        color: Color::White,
        king: Square(4),
        rook: Square(0),
        king_to: Square(2),
        rook_to: Square(3),
        empty: &[Square(1), Square(2), Square(3)],
        transit: Square(3),
    },
    Castle {
        right: 'k',
        color: Color::Black,
        king: Square(60),
        rook: Square(63),
        king_to: Square(62),
        rook_to: Square(61),
        empty: &[Square(61), Square(62)],
        transit: Square(61),
    },
    Castle {
        right: 'q',
        color: Color::Black,
        king: Square(60),
        rook: Square(56),
        king_to: Square(58),
        rook_to: Square(59),
        empty: &[Square(57), Square(58), Square(59)],
        transit: Square(59),
    },
];

/// Why a FEN string was rejected.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum FenError {
    /// Not 4 to 6 fields separated by single spaces.
    #[error("expected 4 to 6 FEN fields, found {0}")]
    FieldCount(usize),
    /// The board does not have 8 ranks.
    #[error("expected 8 ranks, found {0}")]
    RankCount(usize),
    /// A rank (1-8) that does not describe exactly 8 squares.
    #[error("rank {0} does not describe exactly 8 squares")]
    RankLength(u8),
    /// A rank (1-8) with two digits in a row, such as `44`.
    #[error("rank {0} has two digits in a row")]
    AdjacentDigits(u8),
    /// A board character that is neither a digit 1-8 nor a piece of the variant.
    #[error("'{0}' is not a digit 1-8 or a piece of this variant")]
    UnknownPiece(char),
    /// Side to move other than `w` or `b`.
    #[error("side to move {0:?} is not w or b")]
    SideToMove(String),
    /// Castling field other than `-` or a subsequence of `KQkq`.
    #[error("castling field {0:?} is not - or a subsequence of KQkq")]
    Castling(String),
    /// A castling right without its king on e1/e8 and its rook in the matching corner.
    #[error("castling right {0} needs the king on its e-square and a rook on its corner")]
    CastlingWithoutPieces(char),
    /// En passant square that is malformed or inconsistent with the board.
    #[error("en passant square {0:?} is not consistent with the position")]
    EnPassant(String),
    /// A move counter that is not plain decimal digits without leading zeros, or does not fit in a `u32`.
    #[error("move counter {0:?} is not a non-negative integer without sign or leading zeros")]
    Counter(String),
    /// A side without exactly one king.
    #[error("{0:?} must have exactly one king")]
    KingCount(Color),
    /// A pawn on rank 1 or 8.
    #[error("pawn on {0}, a back rank")]
    PawnOnBackRank(Square),
    /// The side that does not move is in check.
    #[error("the side not to move is in check")]
    OpponentInCheck,
}

/// Error returned by [`Position::play`] for a move that is not legal in the position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("illegal move {0}")]
pub struct IllegalMove(pub Move);

pub(crate) type RepetitionKey = ([Option<Piece>; 64], Color, [bool; 4], Option<Square>);

/// A board position of a variant; playing a move returns a new position and leaves this one intact.
#[derive(Clone, Debug)]
pub struct Position {
    rules: Arc<RuleSet>,
    board: [Option<Piece>; 64],
    side: Color,
    castling: [bool; 4],
    en_passant: Option<Square>,
    pub(crate) halfmove: u32,
    fullmove: u32,
}

impl Position {
    /// Parses and validates a FEN for the given variant.
    pub fn from_fen(rules: &Arc<RuleSet>, fen: &str) -> Result<Position, FenError> {
        let fields: Vec<&str> = fen.split(' ').collect();
        if !(4..=6).contains(&fields.len()) {
            return Err(FenError::FieldCount(fields.len()));
        }
        let board = parse_board(rules, fields[0])?;
        let side = match fields[1] {
            "w" => Color::White,
            "b" => Color::Black,
            other => return Err(FenError::SideToMove(other.into())),
        };
        let castling = parse_castling(fields[2])?;
        let en_passant = match fields[3] {
            "-" => None,
            text => Some(
                text.parse::<Square>()
                    .map_err(|_| FenError::EnPassant(text.into()))?,
            ),
        };
        let counter = |i: usize, default: u32| match fields.get(i) {
            Some(text)
                if text.bytes().all(|b| b.is_ascii_digit())
                    && (*text == "0" || !text.starts_with('0')) =>
            {
                text.parse().map_err(|_| FenError::Counter((*text).into()))
            }
            Some(text) => Err(FenError::Counter((*text).into())),
            None => Ok(default),
        };
        let position = Position {
            rules: Arc::clone(rules),
            board,
            side,
            castling,
            en_passant,
            halfmove: counter(4, 0)?,
            fullmove: counter(5, 1)?,
        };
        position.validate(fields[3])?;
        Ok(position)
    }

    /// The position as FEN; the en passant square appears only when an en passant capture is legal.
    pub fn to_fen(&self) -> String {
        let mut fen = String::new();
        for rank in (0..8).rev() {
            let mut empty = 0;
            for file in 0..8 {
                match self.board[rank * 8 + file] {
                    None => empty += 1,
                    Some(piece) => {
                        if empty > 0 {
                            fen.push_str(&empty.to_string());
                            empty = 0;
                        }
                        fen.push(piece.to_char());
                    }
                }
            }
            if empty > 0 {
                fen.push_str(&empty.to_string());
            }
            if rank > 0 {
                fen.push('/');
            }
        }
        fen.push_str(match self.side {
            Color::White => " w ",
            Color::Black => " b ",
        });
        let rights: String = CASTLES
            .iter()
            .zip(self.castling)
            .filter(|&(_, on)| on)
            .map(|(c, _)| c.right)
            .collect();
        fen.push_str(if rights.is_empty() { "-" } else { &rights });
        match self.capturable_en_passant() {
            Some(sq) => fen.push_str(&format!(" {sq}")),
            None => fen.push_str(" -"),
        }
        fen.push_str(&format!(" {} {}", self.halfmove, self.fullmove));
        fen
    }

    /// All legal moves of the side to move.
    pub fn legal_moves(&self) -> Vec<Move> {
        let mut moves = self.pseudo_moves();
        moves.retain(|&mv| !self.apply(mv).king_attacked(self.side));
        moves
    }

    /// The position after `mv`, or an error if `mv` is not legal here.
    pub fn play(&self, mv: Move) -> Result<Position, IllegalMove> {
        if !self.pseudo_moves().contains(&mv) {
            return Err(IllegalMove(mv));
        }
        let next = self.apply(mv);
        if next.king_attacked(self.side) {
            return Err(IllegalMove(mv));
        }
        Ok(next)
    }

    /// `mv` in algebraic notation, such as `Nf3`, `exd5`, `O-O` or `a8=Q#`, or an error if it is
    /// not legal here. A piece of the variant uses its own letter.
    pub fn san(&self, mv: Move) -> Result<String, IllegalMove> {
        let next = self.play(mv)?;
        let piece = self.piece_at(mv.from).ok_or(IllegalMove(mv))?;
        let castle = CASTLES
            .iter()
            .find(|c| c.king == mv.from && c.king_to == mv.to && is(Some(piece), c.color, 'k'));
        let pawn = is(Some(piece), piece.color, 'p');
        let mut san = String::new();
        if let Some(castle) = castle {
            san.push_str(if castle.king_to.file() > castle.king.file() {
                "O-O"
            } else {
                "O-O-O"
            });
        } else {
            let captures =
                self.piece_at(mv.to).is_some() || (pawn && mv.from.file() != mv.to.file());
            let file = char::from(b'a' + mv.from.file());
            if pawn {
                if captures {
                    san.push(file);
                }
            } else {
                san.push(piece.letter.to_char().to_ascii_uppercase());
                let rivals: Vec<Square> = self
                    .legal_moves()
                    .iter()
                    .filter(|other| other.to == mv.to && other.from != mv.from)
                    .filter(|other| self.piece_at(other.from) == Some(piece))
                    .map(|other| other.from)
                    .collect();
                let same_file = rivals.iter().any(|sq| sq.file() == mv.from.file());
                let same_rank = rivals.iter().any(|sq| sq.rank() == mv.from.rank());
                if !rivals.is_empty() && (!same_file || same_rank) {
                    san.push(file);
                }
                if same_file {
                    san.push(char::from(b'1' + mv.from.rank()));
                }
            }
            if captures {
                san.push('x');
            }
            san.push_str(&mv.to.to_string());
            if let Some(letter) = mv.promotion {
                san.push('=');
                san.push(letter.to_char().to_ascii_uppercase());
            }
        }
        if next.is_check() {
            san.push(if next.legal_moves().is_empty() {
                '#'
            } else {
                '+'
            });
        }
        Ok(san)
    }

    /// Whether the side to move is in check.
    pub fn is_check(&self) -> bool {
        self.king_attacked(self.side)
    }

    /// The side to move.
    pub fn side_to_move(&self) -> Color {
        self.side
    }

    /// The piece on `sq`, if any.
    pub fn piece_at(&self, sq: Square) -> Option<Piece> {
        self.board[sq.index()]
    }

    /// The variant this position belongs to.
    pub fn rules(&self) -> &Arc<RuleSet> {
        &self.rules
    }

    pub(crate) fn repetition_key(&self) -> RepetitionKey {
        (
            self.board,
            self.side,
            self.castling,
            self.capturable_en_passant(),
        )
    }

    pub(crate) fn apply(&self, mv: Move) -> Position {
        let mut next = self.clone();
        let Some(piece) = self.board[mv.from.index()] else {
            return next;
        };
        let pawn = is(Some(piece), piece.color, 'p');
        let captured = self.board[mv.to.index()].is_some();
        next.board[mv.from.index()] = None;
        next.board[mv.to.index()] = Some(Piece {
            letter: mv.promotion.unwrap_or(piece.letter),
            ..piece
        });
        next.en_passant = None;
        if pawn {
            if Some(mv.to) == self.en_passant
                && !captured
                && let Some(victim) = Square::new(mv.to.file(), mv.from.rank())
            {
                next.board[victim.index()] = None;
            }
            if mv.to.rank().abs_diff(mv.from.rank()) == 2 {
                next.en_passant = Square::new(mv.from.file(), (mv.from.rank() + mv.to.rank()) / 2);
            }
        }
        if is(Some(piece), piece.color, 'k')
            && let Some(castle) = CASTLES
                .iter()
                .find(|c| c.king == mv.from && c.king_to == mv.to)
        {
            next.board[castle.rook_to.index()] = next.board[castle.rook.index()].take();
        }
        for (right, castle) in next.castling.iter_mut().zip(&CASTLES) {
            if [castle.king, castle.rook]
                .iter()
                .any(|&sq| sq == mv.from || sq == mv.to)
            {
                *right = false;
            }
        }
        next.halfmove = if pawn || captured {
            0
        } else {
            self.halfmove.saturating_add(1)
        };
        if self.side == Color::Black {
            next.fullmove = self.fullmove.saturating_add(1);
        }
        next.side = self.side.opposite();
        next
    }

    fn validate(&self, en_passant_text: &str) -> Result<(), FenError> {
        for color in [Color::White, Color::Black] {
            if self.board.iter().filter(|&&p| is(p, color, 'k')).count() != 1 {
                return Err(FenError::KingCount(color));
            }
        }
        for sq in Square::all() {
            let back_rank = sq.rank() == 0 || sq.rank() == 7;
            if back_rank && self.board[sq.index()].is_some_and(|p| p.letter.to_char() == 'p') {
                return Err(FenError::PawnOnBackRank(sq));
            }
        }
        for (&right, castle) in self.castling.iter().zip(&CASTLES) {
            if right
                && !(is(self.board[castle.king.index()], castle.color, 'k')
                    && is(self.board[castle.rook.index()], castle.color, 'r'))
            {
                return Err(FenError::CastlingWithoutPieces(castle.right));
            }
        }
        if let Some(ep) = self.en_passant {
            let (rank, toward_pawn) = match self.side {
                Color::White => (5, -1),
                Color::Black => (2, 1),
            };
            let empty = |sq: Option<Square>| sq.is_some_and(|s| self.board[s.index()].is_none());
            let consistent = ep.rank() == rank
                && empty(Some(ep))
                && empty(offset(ep, 0, -toward_pawn))
                && offset(ep, 0, toward_pawn)
                    .is_some_and(|s| is(self.board[s.index()], self.side.opposite(), 'p'));
            if !consistent {
                return Err(FenError::EnPassant(en_passant_text.into()));
            }
        }
        if self.king_attacked(self.side.opposite()) {
            return Err(FenError::OpponentInCheck);
        }
        Ok(())
    }

    fn capturable_en_passant(&self) -> Option<Square> {
        let ep = self.en_passant?;
        self.legal_moves()
            .iter()
            .any(|m| m.to == ep && is(self.board[m.from.index()], self.side, 'p'))
            .then_some(ep)
    }

    fn king_attacked(&self, color: Color) -> bool {
        Square::all()
            .find(|sq| is(self.board[sq.index()], color, 'k'))
            .is_some_and(|king| self.attacked(king, color.opposite()))
    }

    fn attacked(&self, target: Square, by: Color) -> bool {
        Square::all().any(|from| match self.board[from.index()] {
            Some(piece) if piece.color == by => self
                .rules
                .steps(piece)
                .iter()
                .any(|step| step.captures && self.walk(from, step, |sq| sq == target)),
            _ => false,
        })
    }

    fn walk(&self, from: Square, step: &Step, mut visit: impl FnMut(Square) -> bool) -> bool {
        let occupied = |sq: Square| self.board[sq.index()].is_some();
        let (df, dr) = (step.dfile, step.drank);
        match &step.kind {
            Kind::Leap { blockers } => {
                blockers
                    .iter()
                    .all(|&(bf, br)| offset(from, bf, br).is_some_and(|b| !occupied(b)))
                    && offset(from, df, dr).is_some_and(visit)
            }
            Kind::Slide { range } => {
                let mut sq = from;
                for _ in 0..*range {
                    let Some(next) = offset(sq, df, dr) else {
                        break;
                    };
                    if visit(next) {
                        return true;
                    }
                    if occupied(next) {
                        break;
                    }
                    sq = next;
                }
                false
            }
            Kind::Cannon | Kind::Grasshopper => {
                let mut sq = from;
                let mut screened = false;
                while let Some(next) = offset(sq, df, dr) {
                    if screened {
                        if visit(next) {
                            return true;
                        }
                        if occupied(next) || step.kind == Kind::Grasshopper {
                            break;
                        }
                    } else if occupied(next) {
                        screened = true;
                    }
                    sq = next;
                }
                false
            }
        }
    }

    fn pseudo_moves(&self) -> Vec<Move> {
        let mut moves = Vec::new();
        for from in Square::all() {
            let Some(piece) = self.board[from.index()] else {
                continue;
            };
            if piece.color != self.side {
                continue;
            }
            if piece.letter.to_char() == 'p' {
                self.pawn_moves(from, &mut moves);
                continue;
            }
            let mut targets = 0u64;
            for step in self.rules.steps(piece) {
                self.walk(from, step, |sq| {
                    let reachable = match self.board[sq.index()] {
                        None => step.moves,
                        Some(other) => other.color != self.side && step.captures,
                    };
                    if reachable {
                        targets |= 1 << sq.index();
                    }
                    false
                });
            }
            while targets != 0 {
                moves.push(Move {
                    from,
                    to: Square(targets.trailing_zeros() as u8),
                    promotion: None,
                });
                targets &= targets - 1;
            }
            if piece.letter.to_char() == 'k' {
                self.castling_moves(&mut moves);
            }
        }
        moves
    }

    fn castling_moves(&self, moves: &mut Vec<Move>) {
        let them = self.side.opposite();
        for (&right, castle) in self.castling.iter().zip(&CASTLES) {
            if right
                && castle.color == self.side
                && castle
                    .empty
                    .iter()
                    .all(|sq| self.board[sq.index()].is_none())
                && !self.attacked(castle.king, them)
                && !self.attacked(castle.transit, them)
            {
                moves.push(Move {
                    from: castle.king,
                    to: castle.king_to,
                    promotion: None,
                });
            }
        }
    }

    fn pawn_moves(&self, from: Square, moves: &mut Vec<Move>) {
        let (dir, start_rank) = match self.side {
            Color::White => (1, 1),
            Color::Black => (-1, 6),
        };
        if let Some(one) = offset(from, 0, dir)
            && self.board[one.index()].is_none()
        {
            self.push_pawn_move(from, one, moves);
            if from.rank() == start_rank
                && let Some(two) = offset(from, 0, 2 * dir)
                && self.board[two.index()].is_none()
            {
                self.push_pawn_move(from, two, moves);
            }
        }
        for df in [-1, 1] {
            let Some(to) = offset(from, df, dir) else {
                continue;
            };
            let enemy = self.board[to.index()].is_some_and(|p| p.color != self.side);
            if enemy || Some(to) == self.en_passant {
                self.push_pawn_move(from, to, moves);
            }
        }
    }

    fn push_pawn_move(&self, from: Square, to: Square, moves: &mut Vec<Move>) {
        if to.rank() == 0 || to.rank() == 7 {
            for &letter in self.rules.promotion() {
                moves.push(Move {
                    from,
                    to,
                    promotion: Some(letter),
                });
            }
        } else {
            moves.push(Move {
                from,
                to,
                promotion: None,
            });
        }
    }
}

fn is(piece: Option<Piece>, color: Color, letter: char) -> bool {
    piece.is_some_and(|p| p.color == color && p.letter.to_char() == letter)
}

fn offset(sq: Square, df: i8, dr: i8) -> Option<Square> {
    let file = u8::try_from(sq.file() as i8 + df).ok()?;
    let rank = u8::try_from(sq.rank() as i8 + dr).ok()?;
    Square::new(file, rank)
}

fn parse_board(rules: &RuleSet, text: &str) -> Result<[Option<Piece>; 64], FenError> {
    let rows: Vec<&str> = text.split('/').collect();
    if rows.len() != 8 {
        return Err(FenError::RankCount(rows.len()));
    }
    let mut board = [None; 64];
    for (rank, row) in (0..8u8).rev().zip(rows) {
        let mut file = 0u8;
        let mut after_digit = false;
        for ch in row.chars() {
            if let Some(n) = ch.to_digit(10)
                && (1..=8).contains(&n)
            {
                if after_digit {
                    return Err(FenError::AdjacentDigits(rank + 1));
                }
                after_digit = true;
                file = file.saturating_add(n as u8);
            } else {
                let letter = PieceLetter::new(ch.to_ascii_lowercase())
                    .filter(|&l| rules.has_piece(l))
                    .ok_or(FenError::UnknownPiece(ch))?;
                let sq = Square::new(file, rank).ok_or(FenError::RankLength(rank + 1))?;
                let color = if ch.is_ascii_uppercase() {
                    Color::White
                } else {
                    Color::Black
                };
                board[sq.index()] = Some(Piece { color, letter });
                file += 1;
                after_digit = false;
            }
            if file > 8 {
                return Err(FenError::RankLength(rank + 1));
            }
        }
        if file != 8 {
            return Err(FenError::RankLength(rank + 1));
        }
    }
    Ok(board)
}

fn parse_castling(text: &str) -> Result<[bool; 4], FenError> {
    let mut rights = [false; 4];
    if text.is_empty() {
        return Err(FenError::Castling(text.into()));
    }
    if text == "-" {
        return Ok(rights);
    }
    let mut last = None;
    for ch in text.chars() {
        match CASTLES.iter().position(|c| c.right == ch) {
            Some(i) if last.is_none_or(|l| i > l) => {
                rights[i] = true;
                last = Some(i);
            }
            _ => return Err(FenError::Castling(text.into())),
        }
    }
    Ok(rights)
}
