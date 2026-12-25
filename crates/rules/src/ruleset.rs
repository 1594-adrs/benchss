use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;
use thiserror::Error;

use crate::betza::{self, BetzaError, Step};
use crate::position::{FenError, Position};
use crate::types::{Piece, PieceLetter};

const STANDARD_JSON: &str = include_str!("../variants/standard.json");
const STANDARD_PIECES: [(char, &str, &str); 6] = [
    ('k', "King", "K"),
    ('q', "Queen", "Q"),
    ('r', "Rook", "R"),
    ('b', "Bishop", "B"),
    ('n', "Knight", "N"),
    ('p', "Pawn", "fmWfcF"),
];
const DEFAULT_PROMOTION: [char; 4] = ['q', 'r', 'b', 'n'];
const MAX_NEW_PIECES: usize = 20;
const MAX_NAME: usize = 64;
const MAX_DESCRIPTION: usize = 300;

/// A piece type of a variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PieceDef {
    /// Lowercase letter; the uppercase form is the white piece in FEN.
    pub letter: PieceLetter,
    /// Display name.
    pub name: String,
    /// Movement in Betza notation; informative only for the pawn, whose special rules are built in.
    pub betza: String,
    /// Optional text shown to players.
    pub description: Option<String>,
}

/// Why a variant definition was rejected.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum RuleSetError {
    /// Malformed JSON, a missing field or an unknown field.
    #[error("invalid variant JSON: {0}")]
    Json(String),
    /// `name` does not match `[a-z0-9-]+`.
    #[error("invalid variant name {0:?}: expected [a-z0-9-]+")]
    InvalidName(String),
    /// More than 20 custom pieces.
    #[error("{0} custom pieces given; the maximum is 20")]
    TooManyPieces(usize),
    /// A custom piece letter outside `a`-`z`.
    #[error("piece letter '{0}' is not a lowercase letter a-z")]
    InvalidLetter(char),
    /// A custom piece with an empty name.
    #[error("piece '{0}' has an empty name")]
    EmptyPieceName(char),
    /// A custom piece letter that belongs to a standard piece.
    #[error("piece letter '{0}' is reserved for a standard piece")]
    StandardLetter(char),
    /// A text with more characters than allowed.
    #[error("{field} has more than {max} characters")]
    TooLong {
        /// Which text.
        field: String,
        /// The most characters it may have.
        max: usize,
    },
    /// A name or description with a line break or another control character.
    #[error("{0} has a line break or another control character")]
    ControlCharacter(String),
    /// Two custom pieces with the same letter.
    #[error("piece letter '{0}' is used twice")]
    DuplicateLetter(char),
    /// A custom piece whose Betza string was rejected.
    #[error("piece '{letter}': {source}")]
    Betza {
        /// Letter of the failing piece.
        letter: char,
        /// The parser error, with character and position.
        source: BetzaError,
    },
    /// `promotion` is an empty list.
    #[error("promotion list is empty")]
    EmptyPromotion,
    /// A promotion letter that is `k`, `p`, uppercase or not a piece of the variant.
    #[error("promotion letter '{0}' is not q, r, b, n or a custom piece")]
    InvalidPromotion(char),
    /// A promotion letter listed twice.
    #[error("promotion letter '{0}' is listed twice")]
    DuplicatePromotion(char),
    /// `start_fen` fails FEN validation.
    #[error("invalid start_fen: {0}")]
    StartFen(#[source] FenError),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VariantJson {
    name: String,
    pieces: Vec<PieceJson>,
    start_fen: String,
    promotion: Option<Vec<char>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PieceJson {
    letter: char,
    name: String,
    betza: String,
    description: Option<String>,
}

fn check_text(field: &str, text: &str, max: usize) -> Result<(), RuleSetError> {
    if text.chars().any(char::is_control) {
        return Err(RuleSetError::ControlCharacter(field.to_owned()));
    }
    if text.chars().count() > max {
        let field = field.to_owned();
        return Err(RuleSetError::TooLong { field, max });
    }
    Ok(())
}

/// A chess variant: the six standard pieces plus custom pieces, its start position and promotion choices.
#[derive(Debug)]
pub struct RuleSet {
    name: String,
    pieces: Vec<PieceDef>,
    steps: [[Vec<Step>; 2]; 26],
    start_fen: String,
    promotion: Vec<PieceLetter>,
}

impl RuleSet {
    /// Standard chess, loaded from the embedded `variants/standard.json`.
    pub fn standard() -> Arc<RuleSet> {
        match RuleSet::from_json(STANDARD_JSON) {
            Ok(rules) => rules,
            Err(error) => unreachable!("embedded standard.json is invalid: {error}"),
        }
    }

    /// Loads and validates a variant from its JSON definition.
    pub fn from_json(json: &str) -> Result<Arc<RuleSet>, RuleSetError> {
        let rules = RuleSet::from_saved_json(json)?;
        check_text("the variant name", &rules.name, MAX_NAME)?;
        for piece in &rules.pieces {
            let letter = piece.letter.to_char();
            check_text(&format!("the name of '{letter}'"), &piece.name, MAX_NAME)?;
            let description = piece.description.as_deref().unwrap_or_default();
            check_text(
                &format!("the description of '{letter}'"),
                description,
                MAX_DESCRIPTION,
            )?;
        }
        Ok(rules)
    }

    /// Loads the variant of a saved match, which may be older than the limits on texts that
    /// [`RuleSet::from_json`] applies.
    pub fn from_saved_json(json: &str) -> Result<Arc<RuleSet>, RuleSetError> {
        let variant: VariantJson =
            serde_json::from_str(json).map_err(|e| RuleSetError::Json(e.to_string()))?;
        let name_ok = !variant.name.is_empty()
            && variant
                .name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !name_ok {
            return Err(RuleSetError::InvalidName(variant.name));
        }
        if variant.pieces.len() > MAX_NEW_PIECES {
            return Err(RuleSetError::TooManyPieces(variant.pieces.len()));
        }

        let standard = STANDARD_PIECES
            .iter()
            .map(|&(letter, name, betza)| PieceJson {
                letter,
                name: name.into(),
                betza: betza.into(),
                description: None,
            });
        let mut pieces: Vec<PieceDef> = Vec::new();
        let mut steps: [[Vec<Step>; 2]; 26] = std::array::from_fn(|_| [Vec::new(), Vec::new()]);
        for piece in standard.chain(variant.pieces) {
            let letter =
                PieceLetter::new(piece.letter).ok_or(RuleSetError::InvalidLetter(piece.letter))?;
            if let Some(index) = pieces.iter().position(|p| p.letter == letter) {
                return Err(if index < STANDARD_PIECES.len() {
                    RuleSetError::StandardLetter(piece.letter)
                } else {
                    RuleSetError::DuplicateLetter(piece.letter)
                });
            }
            if piece.name.is_empty() {
                return Err(RuleSetError::EmptyPieceName(piece.letter));
            }
            let white = betza::parse(&piece.betza).map_err(|source| RuleSetError::Betza {
                letter: piece.letter,
                source,
            })?;
            let black = white.iter().map(Step::rotated).collect();
            steps[letter.index()] = [white, black];
            pieces.push(PieceDef {
                letter,
                name: piece.name,
                betza: piece.betza,
                description: piece.description,
            });
        }

        let requested = variant
            .promotion
            .unwrap_or_else(|| DEFAULT_PROMOTION.to_vec());
        if requested.is_empty() {
            return Err(RuleSetError::EmptyPromotion);
        }
        let mut promotion: Vec<PieceLetter> = Vec::new();
        for c in requested {
            let def = pieces
                .iter()
                .find(|p| p.letter.to_char() == c && !matches!(c, 'k' | 'p'))
                .ok_or(RuleSetError::InvalidPromotion(c))?;
            if promotion.contains(&def.letter) {
                return Err(RuleSetError::DuplicatePromotion(c));
            }
            promotion.push(def.letter);
        }

        let mut rules = Arc::new(RuleSet {
            name: variant.name,
            pieces,
            steps,
            start_fen: variant.start_fen,
            promotion,
        });
        let start_fen = Position::from_fen(&rules, &rules.start_fen)
            .map_err(RuleSetError::StartFen)?
            .to_fen();
        if let Some(unique) = Arc::get_mut(&mut rules) {
            unique.start_fen = start_fen;
        }
        Ok(rules)
    }

    /// The start position of the variant.
    pub fn start(self: &Arc<Self>) -> Position {
        match Position::from_fen(self, &self.start_fen) {
            Ok(position) => position,
            Err(error) => unreachable!("start_fen was validated by from_json: {error}"),
        }
    }

    pub(crate) fn has_piece(&self, letter: PieceLetter) -> bool {
        self.piece(letter).is_some()
    }

    pub(crate) fn steps(&self, piece: Piece) -> &[Step] {
        &self.steps[piece.letter.index()][piece.color as usize]
    }

    /// The piece types a pawn may promote to, in the order of the variant JSON.
    pub fn promotion(&self) -> &[PieceLetter] {
        &self.promotion
    }

    /// The piece of the variant with this letter, if any.
    pub fn piece(&self, letter: PieceLetter) -> Option<&PieceDef> {
        self.pieces.iter().find(|p| p.letter == letter)
    }

    /// The Fairy-Stockfish variant name, `benchss-<name>`: the value of `UCI_Variant`.
    pub fn fairy_variant(&self) -> String {
        format!("benchss-{}", self.name)
    }

    /// The variant as JSON that [`RuleSet::from_json`] loads back into the same variant.
    pub fn to_json(&self) -> String {
        let pieces: Vec<serde_json::Value> = self
            .custom_pieces()
            .iter()
            .map(|p| {
                json!({
                    "letter": p.letter.to_char(),
                    "name": p.name,
                    "betza": p.betza,
                    "description": p.description,
                })
            })
            .collect();
        let promotion: Vec<char> = self.promotion.iter().map(|l| l.to_char()).collect();
        json!({
            "name": self.name,
            "pieces": pieces,
            "start_fen": self.start_fen,
            "promotion": promotion,
        })
        .to_string()
    }

    /// The variant name, matching `[a-z0-9-]+`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Every piece of the variant: the six standard ones first (`k q r b n p`), then the custom ones in JSON order.
    pub fn pieces(&self) -> &[PieceDef] {
        &self.pieces
    }

    /// The pieces that the variant adds to the six standard ones, in JSON order.
    pub fn custom_pieces(&self) -> &[PieceDef] {
        &self.pieces[STANDARD_PIECES.len()..]
    }

    /// The variant as a Fairy-Stockfish `variants.ini` section named `benchss-<name>`.
    pub fn to_fairy_ini(&self) -> String {
        let mut ini = format!("[{}:chess]\n", self.fairy_variant());
        for (i, piece) in self.custom_pieces().iter().enumerate() {
            ini.push_str(&format!(
                "customPiece{} = {}:{}\n",
                i + 1,
                piece.letter.to_char(),
                piece.betza
            ));
        }
        ini.push_str(&format!("startFen = {}\n", self.start_fen));
        let promotion: String = self.promotion.iter().map(|l| l.to_char()).collect();
        if promotion != String::from_iter(DEFAULT_PROMOTION) {
            ini.push_str(&format!("promotionPieceTypes = {promotion}\n"));
        }
        ini.push_str("pieceToCharTable = -\n");
        ini
    }
}
