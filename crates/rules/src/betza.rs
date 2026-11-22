use thiserror::Error;

/// One movement vector of a piece, seen from White.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub dfile: i8,
    pub drank: i8,
    pub moves: bool,
    pub captures: bool,
    pub kind: Kind,
}

/// How a [`Step`] travels along its vector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Jumps straight to the target; every square in `blockers` (relative to the origin) must be empty.
    Leap { blockers: Vec<(i8, i8)> },
    /// Repeats the vector up to `range` times and stops at the first piece; 7 covers the whole board.
    Slide { range: u8 },
    /// `p`: passes exactly one piece of any color, then lands on any square beyond it up to and including the next piece.
    Cannon,
    /// `g`: passes exactly one piece of any color and lands only on the square right after it.
    Grasshopper,
}

impl Step {
    fn vector(&self) -> (i8, i8) {
        (self.dfile, self.drank)
    }

    /// The same step for Black: the pattern rotated 180°.
    pub(crate) fn rotated(&self) -> Step {
        let kind = match &self.kind {
            Kind::Leap { blockers } => Kind::Leap {
                blockers: blockers.iter().map(|&(f, r)| (-f, -r)).collect(),
            },
            other => other.clone(),
        };
        Step {
            dfile: -self.dfile,
            drank: -self.drank,
            kind,
            ..*self
        }
    }
}

/// Why a Betza string was rejected; `pos` is the byte index of `ch` in the string.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum BetzaError {
    /// The string is empty.
    #[error("empty Betza string")]
    Empty,
    /// A character outside the supported subset.
    #[error("unsupported character '{ch}' at byte {pos}")]
    UnexpectedChar {
        /// Offending character.
        ch: char,
        /// Byte index of `ch`.
        pos: usize,
    },
    /// The string ends with a modifier that has no atom after it.
    #[error("modifier '{ch}' at byte {pos} has no atom after it")]
    MissingAtom {
        /// Offending character.
        ch: char,
        /// Byte index of `ch`.
        pos: usize,
    },
    /// A second modality, direction or `n`/`p`/`g` in the same term.
    #[error("modifier '{ch}' at byte {pos} repeats a modifier kind already given in this term")]
    RepeatedModifier {
        /// Offending character.
        ch: char,
        /// Byte index of `ch`.
        pos: usize,
    },
    /// A modifier the atom does not admit.
    #[error("modifier '{ch}' at byte {pos} is not allowed on this atom")]
    ModifierNotAllowed {
        /// Offending character.
        ch: char,
        /// Byte index of `ch`.
        pos: usize,
    },
    /// A digit outside `1`-`7`, a second digit, or one after something other than `W F N R B Q`.
    #[error("digit '{ch}' at byte {pos} is not allowed here")]
    InvalidDigit {
        /// Offending character.
        ch: char,
        /// Byte index of `ch`.
        pos: usize,
    },
    /// A doubled atom other than `WW`, `FF` or `NN`.
    #[error("atom '{ch}' at byte {pos} cannot be doubled; only WW, FF and NN can")]
    InvalidDouble {
        /// Offending character.
        ch: char,
        /// Byte index of `ch`.
        pos: usize,
    },
    /// A term that gives a vector an earlier term already gives with an overlapping modality.
    #[error("atom '{ch}' at byte {pos} repeats a vector with the same modality")]
    DuplicateVector {
        /// Offending character.
        ch: char,
        /// Byte index of `ch`.
        pos: usize,
    },
    /// A term the reference engine merges with an earlier one instead of adding their moves:
    /// a slider and a hopper, or a `p` and a `g` hopper, on the same line family; `nD` or `nA`
    /// with a hopper along its lines; or a knight rider with `nN`.
    #[error(
        "atom '{ch}' at byte {pos} cannot be combined with an earlier term of the same modality"
    )]
    MixedTerms {
        /// Offending character.
        ch: char,
        /// Byte index of `ch`.
        pos: usize,
    },
}

/// Parses a Betza string of the supported subset into the piece's steps, seen from White.
pub(crate) fn parse(betza: &str) -> Result<Vec<Step>, BetzaError> {
    let chars: Vec<(usize, char)> = betza.char_indices().collect();
    if chars.is_empty() {
        return Err(BetzaError::Empty);
    }
    let mut steps: Vec<Step> = Vec::new();
    let mut first_mix = None;
    let mut i = 0;
    while i < chars.len() {
        let (term, (pos, ch), next) = parse_term(&chars, i)?;
        let overlaps = |a: &Step, b: &Step| {
            a.dfile == b.dfile
                && a.drank == b.drank
                && ((a.moves && b.moves) || (a.captures && b.captures))
        };
        if term.iter().any(|a| steps.iter().any(|b| overlaps(a, b))) {
            return Err(BetzaError::DuplicateVector { ch, pos });
        }
        steps.extend(term);
        if first_mix.is_none() && mixed(&steps) {
            first_mix = Some((ch, pos));
        }
        i = next;
    }
    if let Some((ch, pos)) = first_mix
        && mixed(&steps)
    {
        return Err(BetzaError::MixedTerms { ch, pos });
    }
    Ok(steps)
}

type Term = (Vec<Step>, (usize, char), usize);

fn parse_term(chars: &[(usize, char)], mut i: usize) -> Result<Term, BetzaError> {
    let mut modality = None;
    let mut direction: Option<(usize, char, Option<char>)> = None;
    let mut special = None;
    let (atom_pos, atom) = loop {
        let Some(&(pos, ch)) = chars.get(i) else {
            let &(pos, ch) = chars.last().ok_or(BetzaError::Empty)?;
            return Err(BetzaError::MissingAtom { ch, pos });
        };
        match ch {
            'm' | 'c' => set_once(&mut modality, (pos, ch), ch, pos)?,
            'n' | 'p' | 'g' => set_once(&mut special, (pos, ch), ch, pos)?,
            'f' | 'b' | 'l' | 'r' | 'v' | 's' => {
                let second = match (ch, chars.get(i + 1).map(|&(_, c)| c)) {
                    (a, Some(b)) if a == b => Some(b),
                    ('f' | 'b', Some(b @ ('l' | 'r' | 's'))) => Some(b),
                    _ => None,
                };
                set_once(&mut direction, (pos, ch, second), ch, pos)?;
                if second.is_some() {
                    i += 1;
                }
            }
            _ if !offsets(ch).is_empty() => break (pos, ch),
            '0'..='9' => return Err(BetzaError::InvalidDigit { ch, pos }),
            _ => return Err(BetzaError::UnexpectedChar { ch, pos }),
        }
        i += 1;
    };
    i += 1;

    let mut doubled = false;
    if let Some(&(pos, ch)) = chars.get(i)
        && ch == atom
    {
        if !matches!(atom, 'W' | 'F' | 'N') {
            return Err(BetzaError::InvalidDouble { ch, pos });
        }
        doubled = true;
        i += 1;
    }
    let mut digit = None;
    if let Some(&(pos, ch)) = chars.get(i)
        && let Some(d) = ch.to_digit(10)
    {
        if !(1..=7).contains(&d) || doubled || !matches!(atom, 'W' | 'F' | 'N' | 'R' | 'B' | 'Q') {
            return Err(BetzaError::InvalidDigit { ch, pos });
        }
        digit = Some(d as u8);
        i += 1;
        if let Some(&(pos, ch)) = chars.get(i)
            && ch.is_ascii_digit()
        {
            return Err(BetzaError::InvalidDigit { ch, pos });
        }
    }

    if let Some((pos, ch)) = special {
        let allowed = match ch {
            'n' => matches!(atom, 'N' | 'A' | 'Z' | 'D') && !doubled,
            _ => matches!(atom, 'R' | 'B'),
        };
        if !allowed || digit.is_some() {
            return Err(BetzaError::ModifierNotAllowed { ch, pos });
        }
    }
    if let Some((pos, ch, Some(_))) = direction
        && matches!(atom, 'K' | 'Q')
    {
        return Err(BetzaError::ModifierNotAllowed { ch, pos });
    }

    let (moves, captures) = match modality {
        Some((_, 'm')) => (true, false),
        Some((_, 'c')) => (false, true),
        _ => (true, true),
    };
    let range = if doubled {
        Some(7)
    } else {
        digit.or(matches!(atom, 'R' | 'B' | 'Q').then_some(7))
    };
    let steps = offsets(atom)
        .into_iter()
        .filter(|&(x, y)| direction.is_none_or(|(_, d, second)| in_direction(d, second, x, y)))
        .map(|(x, y)| Step {
            dfile: x,
            drank: y,
            moves,
            captures,
            kind: match (special, range) {
                (Some((_, 'p')), _) => Kind::Cannon,
                (Some((_, 'g')), _) => Kind::Grasshopper,
                (Some(_), _) => Kind::Leap {
                    blockers: lame_blockers(atom, x, y),
                },
                (None, Some(range)) => Kind::Slide { range },
                (None, None) => Kind::Leap { blockers: vec![] },
            },
        })
        .collect();
    Ok((steps, (atom_pos, atom), i))
}

#[derive(PartialEq, Eq)]
enum Line {
    Vertical,
    Horizontal,
    Diagonal,
    Knight,
    Other,
}

fn line((x, y): (i8, i8)) -> Line {
    match (x.abs(), y.abs()) {
        (0, _) => Line::Vertical,
        (_, 0) => Line::Horizontal,
        (x, y) if x == y => Line::Diagonal,
        (1, 2) | (2, 1) => Line::Knight,
        _ => Line::Other,
    }
}

/// Whether the reference engine would not read these steps as the union of their terms. It
/// generates each slider, hopper and lame type over the directions of every term of the same
/// modality, so a type leaks into directions only another type gives.
fn mixed(steps: &[Step]) -> bool {
    let crosses = |x: &Step, y: &Step| match (&x.kind, &y.kind) {
        (Kind::Leap { blockers }, Kind::Slide { .. }) => {
            !blockers.is_empty()
                && line(x.vector()) == Line::Knight
                && line(y.vector()) == Line::Knight
        }
        (Kind::Leap { .. }, _) | (_, Kind::Leap { .. }) => false,
        (kx, ky) => {
            std::mem::discriminant(kx) != std::mem::discriminant(ky)
                && line(x.vector()) == line(y.vector())
        }
    };
    let pairwise = steps.iter().enumerate().any(|(i, a)| {
        steps[..i].iter().any(|b| {
            ((a.moves && b.moves) || (a.captures && b.captures)) && (crosses(a, b) || crosses(b, a))
        })
    });
    let orthogonal = |s: &Step| matches!(line(s.vector()), Line::Vertical | Line::Horizontal);
    let diagonal = |s: &Step| line(s.vector()) == Line::Diagonal;
    pairwise
        || [true, false].into_iter().any(|moves| {
            let active: Vec<&Step> = steps
                .iter()
                .filter(|s| if moves { s.moves } else { s.captures })
                .collect();
            lame_leaks(&active, orthogonal) || lame_leaks(&active, diagonal)
        })
}

/// `nD` or `nA` next to `p`/`g` hoppers on the same lines: each leaks unless both cover the
/// same directions, hoppers counted per kind and line.
fn lame_leaks(active: &[&Step], family: impl Fn(&Step) -> bool) -> bool {
    let dir = |s: &Step| (s.dfile.signum(), s.drank.signum());
    let lame: Vec<(i8, i8)> = active
        .iter()
        .filter(|s| family(s) && matches!(&s.kind, Kind::Leap { blockers } if !blockers.is_empty()))
        .map(|s| dir(s))
        .collect();
    let hoppers: Vec<&Step> = active
        .iter()
        .copied()
        .filter(|s| family(s) && matches!(s.kind, Kind::Cannon | Kind::Grasshopper))
        .collect();
    !lame.is_empty()
        && (hoppers.iter().any(|h| !lame.contains(&dir(h)))
            || lame.iter().any(|&d| {
                hoppers.iter().any(|h| {
                    line(dir(h)) == line(d)
                        && !hoppers.iter().any(|g| g.kind == h.kind && dir(g) == d)
                })
            }))
}

fn set_once<T>(slot: &mut Option<T>, value: T, ch: char, pos: usize) -> Result<(), BetzaError> {
    if slot.is_some() {
        return Err(BetzaError::RepeatedModifier { ch, pos });
    }
    *slot = Some(value);
    Ok(())
}

fn offsets(atom: char) -> Vec<(i8, i8)> {
    let base: &[(i8, i8)] = match atom {
        'W' | 'R' => &[(0, 1)],
        'F' | 'B' => &[(1, 1)],
        'K' | 'Q' => &[(0, 1), (1, 1)],
        'D' => &[(0, 2)],
        'N' => &[(1, 2)],
        'A' => &[(2, 2)],
        'H' => &[(0, 3)],
        'C' => &[(1, 3)],
        'Z' => &[(2, 3)],
        'G' => &[(3, 3)],
        _ => &[],
    };
    let mut out = Vec::new();
    for &(a, b) in base {
        for (x, y) in [(a, b), (b, a)] {
            for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
                if !out.contains(&(x * sx, y * sy)) {
                    out.push((x * sx, y * sy));
                }
            }
        }
    }
    out
}

fn single(d: char, x: i8, y: i8) -> bool {
    match d {
        'f' => y > 0 && y >= x.abs(),
        'b' => y < 0 && -y >= x.abs(),
        'l' => x < 0 && -x >= y.abs(),
        'r' => x > 0 && x >= y.abs(),
        'v' => y != 0 && y.abs() >= x.abs(),
        _ => x != 0 && x.abs() >= y.abs(),
    }
}

fn in_direction(d: char, second: Option<char>, x: i8, y: i8) -> bool {
    match second {
        Some(side) if side != d => {
            // Pair rules measured on the reference Fairy-Stockfish binary; see docs/pieces.md.
            if x == 0 || y == 0 {
                single(d, x, y) || single(side, x, y)
            } else if x.abs() == y.abs() {
                single(d, x, y) && single(side, x, y)
            } else {
                x.abs() > y.abs() && single(side, x, y) && (y > 0) == (d == 'f')
            }
        }
        _ => single(d, x, y),
    }
}

fn lame_blockers(atom: char, x: i8, y: i8) -> Vec<(i8, i8)> {
    let long = if y.abs() > x.abs() {
        (0, y.signum())
    } else {
        (x.signum(), 0)
    };
    match atom {
        'N' => vec![long],
        'Z' => vec![long, (long.0 + x.signum(), long.1 + y.signum())],
        _ => vec![(x / 2, y / 2)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Vectors the reference Fairy-Stockfish binary gives a piece on d4 of an empty board, own king on a1.
    const PROBE: &str = "
W    W: (0,-1) (-1,0) (1,0) (0,1)
     B: (0,-1) (-1,0) (1,0) (0,1)
fW   W: (0,1)
     B: (0,-1)
bW   W: (0,-1)
     B: (0,1)
lW   W: (-1,0)
     B: (1,0)
rW   W: (1,0)
     B: (-1,0)
vW   W: (0,-1) (0,1)
     B: (0,-1) (0,1)
sW   W: (-1,0) (1,0)
     B: (-1,0) (1,0)
ffW  W: (0,1)
     B: (0,-1)
bbW  W: (0,-1)
     B: (0,1)
llW  W: (-1,0)
     B: (1,0)
rrW  W: (1,0)
     B: (-1,0)
vvW  W: (0,-1) (0,1)
     B: (0,-1) (0,1)
ssW  W: (-1,0) (1,0)
     B: (-1,0) (1,0)
flW  W: (-1,0) (0,1)
     B: (0,-1) (1,0)
frW  W: (1,0) (0,1)
     B: (0,-1) (-1,0)
fsW  W: (-1,0) (1,0) (0,1)
     B: (0,-1) (-1,0) (1,0)
blW  W: (0,-1) (-1,0)
     B: (1,0) (0,1)
brW  W: (0,-1) (1,0)
     B: (-1,0) (0,1)
bsW  W: (0,-1) (-1,0) (1,0)
     B: (-1,0) (1,0) (0,1)
F    W: (-1,-1) (1,-1) (-1,1) (1,1)
     B: (-1,-1) (1,-1) (-1,1) (1,1)
fF   W: (-1,1) (1,1)
     B: (-1,-1) (1,-1)
bF   W: (-1,-1) (1,-1)
     B: (-1,1) (1,1)
lF   W: (-1,-1) (-1,1)
     B: (1,-1) (1,1)
rF   W: (1,-1) (1,1)
     B: (-1,-1) (-1,1)
vF   W: (-1,-1) (1,-1) (-1,1) (1,1)
     B: (-1,-1) (1,-1) (-1,1) (1,1)
sF   W: (-1,-1) (1,-1) (-1,1) (1,1)
     B: (-1,-1) (1,-1) (-1,1) (1,1)
ffF  W: (-1,1) (1,1)
     B: (-1,-1) (1,-1)
bbF  W: (-1,-1) (1,-1)
     B: (-1,1) (1,1)
llF  W: (-1,-1) (-1,1)
     B: (1,-1) (1,1)
rrF  W: (1,-1) (1,1)
     B: (-1,-1) (-1,1)
vvF  W: (-1,-1) (1,-1) (-1,1) (1,1)
     B: (-1,-1) (1,-1) (-1,1) (1,1)
ssF  W: (-1,-1) (1,-1) (-1,1) (1,1)
     B: (-1,-1) (1,-1) (-1,1) (1,1)
flF  W: (-1,1)
     B: (1,-1)
frF  W: (1,1)
     B: (-1,-1)
fsF  W: (-1,1) (1,1)
     B: (-1,-1) (1,-1)
blF  W: (-1,-1)
     B: (1,1)
brF  W: (1,-1)
     B: (-1,1)
bsF  W: (-1,-1) (1,-1)
     B: (-1,1) (1,1)
N    W: (-1,-2) (1,-2) (-2,-1) (2,-1) (-2,1) (2,1) (-1,2) (1,2)
     B: (-1,-2) (1,-2) (-2,-1) (2,-1) (-2,1) (2,1) (-1,2) (1,2)
fN   W: (-1,2) (1,2)
     B: (-1,-2) (1,-2)
bN   W: (-1,-2) (1,-2)
     B: (-1,2) (1,2)
lN   W: (-2,-1) (-2,1)
     B: (2,-1) (2,1)
rN   W: (2,-1) (2,1)
     B: (-2,-1) (-2,1)
vN   W: (-1,-2) (1,-2) (-1,2) (1,2)
     B: (-1,-2) (1,-2) (-1,2) (1,2)
sN   W: (-2,-1) (2,-1) (-2,1) (2,1)
     B: (-2,-1) (2,-1) (-2,1) (2,1)
ffN  W: (-1,2) (1,2)
     B: (-1,-2) (1,-2)
bbN  W: (-1,-2) (1,-2)
     B: (-1,2) (1,2)
llN  W: (-2,-1) (-2,1)
     B: (2,-1) (2,1)
rrN  W: (2,-1) (2,1)
     B: (-2,-1) (-2,1)
vvN  W: (-1,-2) (1,-2) (-1,2) (1,2)
     B: (-1,-2) (1,-2) (-1,2) (1,2)
ssN  W: (-2,-1) (2,-1) (-2,1) (2,1)
     B: (-2,-1) (2,-1) (-2,1) (2,1)
flN  W: (-2,1)
     B: (2,-1)
frN  W: (2,1)
     B: (-2,-1)
fsN  W: (-2,1) (2,1)
     B: (-2,-1) (2,-1)
blN  W: (-2,-1)
     B: (2,1)
brN  W: (2,-1)
     B: (-2,1)
bsN  W: (-2,-1) (2,-1)
     B: (-2,1) (2,1)
K    W: (-1,-1) (0,-1) (1,-1) (-1,0) (1,0) (-1,1) (0,1) (1,1)
     B: (-1,-1) (0,-1) (1,-1) (-1,0) (1,0) (-1,1) (0,1) (1,1)
fK   W: (-1,1) (0,1) (1,1)
     B: (-1,-1) (0,-1) (1,-1)
bK   W: (-1,-1) (0,-1) (1,-1)
     B: (-1,1) (0,1) (1,1)
lK   W: (-1,-1) (-1,0) (-1,1)
     B: (1,-1) (1,0) (1,1)
rK   W: (1,-1) (1,0) (1,1)
     B: (-1,-1) (-1,0) (-1,1)
vK   W: (-1,-1) (0,-1) (1,-1) (-1,1) (0,1) (1,1)
     B: (-1,-1) (0,-1) (1,-1) (-1,1) (0,1) (1,1)
sK   W: (-1,-1) (1,-1) (-1,0) (1,0) (-1,1) (1,1)
     B: (-1,-1) (1,-1) (-1,0) (1,0) (-1,1) (1,1)
ffK  W: (-1,1) (0,1) (1,1)
     B: (-1,-1) (0,-1) (1,-1)
bbK  W: (-1,-1) (0,-1) (1,-1)
     B: (-1,1) (0,1) (1,1)
llK  W: (-1,-1) (-1,0) (-1,1)
     B: (1,-1) (1,0) (1,1)
rrK  W: (1,-1) (1,0) (1,1)
     B: (-1,-1) (-1,0) (-1,1)
vvK  W: (-1,-1) (0,-1) (1,-1) (-1,1) (0,1) (1,1)
     B: (-1,-1) (0,-1) (1,-1) (-1,1) (0,1) (1,1)
ssK  W: (-1,-1) (1,-1) (-1,0) (1,0) (-1,1) (1,1)
     B: (-1,-1) (1,-1) (-1,0) (1,0) (-1,1) (1,1)
Q    W: (0,-3) (3,-3) (-2,-2) (0,-2) (2,-2) (-1,-1) (0,-1) (1,-1) (-3,0) (-2,0) (-1,0) (1,0) (2,0) (3,0) (4,0) (-1,1) (0,1) (1,1) (-2,2) (0,2) (2,2) (-3,3) (0,3) (3,3) (0,4) (4,4)
     B: (0,-3) (3,-3) (-2,-2) (0,-2) (2,-2) (-1,-1) (0,-1) (1,-1) (-3,0) (-2,0) (-1,0) (1,0) (2,0) (3,0) (4,0) (-1,1) (0,1) (1,1) (-2,2) (0,2) (2,2) (-3,3) (0,3) (3,3) (0,4) (4,4)
fQ   W: (-1,1) (0,1) (1,1) (-2,2) (0,2) (2,2) (-3,3) (0,3) (3,3) (0,4) (4,4)
     B: (0,-3) (3,-3) (-2,-2) (0,-2) (2,-2) (-1,-1) (0,-1) (1,-1)
bQ   W: (0,-3) (3,-3) (-2,-2) (0,-2) (2,-2) (-1,-1) (0,-1) (1,-1)
     B: (-1,1) (0,1) (1,1) (-2,2) (0,2) (2,2) (-3,3) (0,3) (3,3) (0,4) (4,4)
lQ   W: (-2,-2) (-1,-1) (-3,0) (-2,0) (-1,0) (-1,1) (-2,2) (-3,3)
     B: (3,-3) (2,-2) (1,-1) (1,0) (2,0) (3,0) (4,0) (1,1) (2,2) (3,3) (4,4)
rQ   W: (3,-3) (2,-2) (1,-1) (1,0) (2,0) (3,0) (4,0) (1,1) (2,2) (3,3) (4,4)
     B: (-2,-2) (-1,-1) (-3,0) (-2,0) (-1,0) (-1,1) (-2,2) (-3,3)
vQ   W: (0,-3) (3,-3) (-2,-2) (0,-2) (2,-2) (-1,-1) (0,-1) (1,-1) (-1,1) (0,1) (1,1) (-2,2) (0,2) (2,2) (-3,3) (0,3) (3,3) (0,4) (4,4)
     B: (0,-3) (3,-3) (-2,-2) (0,-2) (2,-2) (-1,-1) (0,-1) (1,-1) (-1,1) (0,1) (1,1) (-2,2) (0,2) (2,2) (-3,3) (0,3) (3,3) (0,4) (4,4)
sQ   W: (3,-3) (-2,-2) (2,-2) (-1,-1) (1,-1) (-3,0) (-2,0) (-1,0) (1,0) (2,0) (3,0) (4,0) (-1,1) (1,1) (-2,2) (2,2) (-3,3) (3,3) (4,4)
     B: (3,-3) (-2,-2) (2,-2) (-1,-1) (1,-1) (-3,0) (-2,0) (-1,0) (1,0) (2,0) (3,0) (4,0) (-1,1) (1,1) (-2,2) (2,2) (-3,3) (3,3) (4,4)
ffQ  W: (-1,1) (0,1) (1,1) (-2,2) (0,2) (2,2) (-3,3) (0,3) (3,3) (0,4) (4,4)
     B: (0,-3) (3,-3) (-2,-2) (0,-2) (2,-2) (-1,-1) (0,-1) (1,-1)
bbQ  W: (0,-3) (3,-3) (-2,-2) (0,-2) (2,-2) (-1,-1) (0,-1) (1,-1)
     B: (-1,1) (0,1) (1,1) (-2,2) (0,2) (2,2) (-3,3) (0,3) (3,3) (0,4) (4,4)
llQ  W: (-2,-2) (-1,-1) (-3,0) (-2,0) (-1,0) (-1,1) (-2,2) (-3,3)
     B: (3,-3) (2,-2) (1,-1) (1,0) (2,0) (3,0) (4,0) (1,1) (2,2) (3,3) (4,4)
rrQ  W: (3,-3) (2,-2) (1,-1) (1,0) (2,0) (3,0) (4,0) (1,1) (2,2) (3,3) (4,4)
     B: (-2,-2) (-1,-1) (-3,0) (-2,0) (-1,0) (-1,1) (-2,2) (-3,3)
vvQ  W: (0,-3) (3,-3) (-2,-2) (0,-2) (2,-2) (-1,-1) (0,-1) (1,-1) (-1,1) (0,1) (1,1) (-2,2) (0,2) (2,2) (-3,3) (0,3) (3,3) (0,4) (4,4)
     B: (0,-3) (3,-3) (-2,-2) (0,-2) (2,-2) (-1,-1) (0,-1) (1,-1) (-1,1) (0,1) (1,1) (-2,2) (0,2) (2,2) (-3,3) (0,3) (3,3) (0,4) (4,4)
ssQ  W: (3,-3) (-2,-2) (2,-2) (-1,-1) (1,-1) (-3,0) (-2,0) (-1,0) (1,0) (2,0) (3,0) (4,0) (-1,1) (1,1) (-2,2) (2,2) (-3,3) (3,3) (4,4)
     B: (3,-3) (-2,-2) (2,-2) (-1,-1) (1,-1) (-3,0) (-2,0) (-1,0) (1,0) (2,0) (3,0) (4,0) (-1,1) (1,1) (-2,2) (2,2) (-3,3) (3,3) (4,4)
D    W: (0,-2) (-2,0) (2,0) (0,2)
     B: (0,-2) (-2,0) (2,0) (0,2)
A    W: (-2,-2) (2,-2) (-2,2) (2,2)
     B: (-2,-2) (2,-2) (-2,2) (2,2)
H    W: (0,-3) (-3,0) (3,0) (0,3)
     B: (0,-3) (-3,0) (3,0) (0,3)
C    W: (-1,-3) (1,-3) (-3,-1) (3,-1) (-3,1) (3,1) (-1,3) (1,3)
     B: (-1,-3) (1,-3) (-3,-1) (3,-1) (-3,1) (3,1) (-1,3) (1,3)
Z    W: (-2,-3) (2,-3) (-3,-2) (3,-2) (-3,2) (3,2) (-2,3) (2,3)
     B: (-2,-3) (2,-3) (-3,-2) (3,-2) (-3,2) (3,2) (-2,3) (2,3)
G    W: (3,-3) (-3,3) (3,3)
     B: (3,-3) (-3,3) (3,3)
";

    /// Same probe with the kings on b8 and h2, so nothing blocks the piece.
    const PROBE_OPEN: &str = "
flD   W: (-2,0) (0,2)
      B: (0,-2) (2,0)
fsH   W: (-3,0) (3,0) (0,3)
      B: (0,-3) (-3,0) (3,0)
flA   W: (-2,2)
      B: (2,-2)
brG   W: (3,-3)
      B: (-3,3)
fC    W: (-1,3) (1,3)
      B: (-1,-3) (1,-3)
lC    W: (-3,-1) (-3,1)
      B: (3,-1) (3,1)
flC   W: (-3,1)
      B: (3,-1)
frZ   W: (3,2)
      B: (-3,-2)
bsZ   W: (-3,-2) (3,-2)
      B: (-3,2) (3,2)
vZ    W: (-2,-3) (2,-3) (-2,3) (2,3)
      B: (-2,-3) (2,-3) (-2,3) (2,3)
flR   W: (-3,0) (-2,0) (-1,0) (0,1) (0,2) (0,3) (0,4)
      B: (0,-3) (0,-2) (0,-1) (1,0) (2,0) (3,0) (4,0)
fsR   W: (-3,0) (-2,0) (-1,0) (1,0) (2,0) (3,0) (4,0) (0,1) (0,2) (0,3) (0,4)
      B: (0,-3) (0,-2) (0,-1) (-3,0) (-2,0) (-1,0) (1,0) (2,0) (3,0) (4,0)
bR    W: (0,-3) (0,-2) (0,-1)
      B: (0,1) (0,2) (0,3) (0,4)
flB   W: (-1,1) (-2,2) (-3,3)
      B: (3,-3) (2,-2) (1,-1)
bsB   W: (-3,-3) (3,-3) (-2,-2) (2,-2) (-1,-1) (1,-1)
      B: (-1,1) (1,1) (-2,2) (2,2) (-3,3) (3,3) (4,4)
vB    W: (-3,-3) (3,-3) (-2,-2) (2,-2) (-1,-1) (1,-1) (-1,1) (1,1) (-2,2) (2,2) (-3,3) (3,3) (4,4)
      B: (-3,-3) (3,-3) (-2,-2) (2,-2) (-1,-1) (1,-1) (-1,1) (1,1) (-2,2) (2,2) (-3,3) (3,3) (4,4)
sR    W: (-3,0) (-2,0) (-1,0) (1,0) (2,0) (3,0) (4,0)
      B: (-3,0) (-2,0) (-1,0) (1,0) (2,0) (3,0) (4,0)
ffC   W: (-1,3) (1,3)
      B: (-1,-3) (1,-3)
";

    fn targets(steps: &[Step], blocked: (i8, i8)) -> BTreeSet<(i8, i8)> {
        let mut out = BTreeSet::new();
        for step in steps {
            let range = match step.kind {
                Kind::Slide { range } => range as i8,
                _ => 1,
            };
            for k in 1..=range {
                let (x, y) = (step.dfile * k, step.drank * k);
                if !(-3..=4).contains(&x) || !(-3..=4).contains(&y) || (x, y) == blocked {
                    break;
                }
                out.insert((x, y));
            }
        }
        out
    }

    fn vectors(line: &str) -> BTreeSet<(i8, i8)> {
        line.split('(')
            .skip(1)
            .map(|v| {
                let (x, y) = v.trim().trim_end_matches(')').split_once(',').unwrap();
                (x.parse().unwrap(), y.parse().unwrap())
            })
            .collect()
    }

    fn check_table(table: &str, blocked: (i8, i8)) -> usize {
        let lines: Vec<&str> = table.lines().filter(|l| !l.trim().is_empty()).collect();
        for pair in lines.chunks(2) {
            let (betza, white) = pair[0].split_once(" W:").unwrap();
            let black = pair[1].trim().strip_prefix("B:").unwrap();
            let betza = betza.trim();
            if betza.len() == 3 && matches!(betza.as_bytes()[2], b'K' | b'Q') {
                let error = parse(betza).unwrap_err();
                assert!(
                    matches!(error, BetzaError::ModifierNotAllowed { .. }),
                    "{betza}"
                );
                continue;
            }
            let steps = parse(betza).unwrap();
            let rotated: Vec<Step> = steps.iter().map(Step::rotated).collect();
            assert_eq!(targets(&steps, blocked), vectors(white), "{betza} white");
            assert_eq!(targets(&rotated, blocked), vectors(black), "{betza} black");
        }
        lines.len() / 2
    }

    #[test]
    fn reproduces_reference_probe() {
        assert_eq!(check_table(PROBE, (-3, -3)), 89);
        assert_eq!(check_table(PROBE_OPEN, (i8::MAX, i8::MAX)), 18);
    }

    fn leap(blockers: &[(i8, i8)]) -> Kind {
        Kind::Leap {
            blockers: blockers.to_vec(),
        }
    }

    fn step_to(betza: &str, to: (i8, i8)) -> Step {
        parse(betza)
            .unwrap()
            .into_iter()
            .find(|s| (s.dfile, s.drank) == to)
            .unwrap()
    }

    #[test]
    fn lame_leapers_block_on_measured_squares() {
        assert_eq!(step_to("nN", (1, 2)).kind, leap(&[(0, 1)]));
        assert_eq!(step_to("nN", (-2, -1)).kind, leap(&[(-1, 0)]));
        assert_eq!(step_to("nD", (0, -2)).kind, leap(&[(0, -1)]));
        assert_eq!(step_to("nA", (2, -2)).kind, leap(&[(1, -1)]));
        assert_eq!(step_to("nZ", (2, 3)).kind, leap(&[(0, 1), (1, 2)]));
        assert_eq!(step_to("nZ", (-3, 2)).kind, leap(&[(-1, 0), (-2, 1)]));
        assert_eq!(
            step_to("nZ", (2, 3)).rotated().kind,
            leap(&[(0, -1), (-1, -2)])
        );
        assert_eq!(step_to("N", (1, 2)).kind, leap(&[]));
        assert_eq!(parse("fnN"), parse("nfN"));
    }

    #[test]
    fn kinds_ranges_and_modalities() {
        assert_eq!(step_to("W3", (0, 1)).kind, Kind::Slide { range: 3 });
        assert_eq!(step_to("N2", (1, 2)).kind, Kind::Slide { range: 2 });
        assert_eq!(step_to("NN", (1, 2)).kind, Kind::Slide { range: 7 });
        assert_eq!(step_to("R", (0, -1)).kind, Kind::Slide { range: 7 });
        assert_eq!(step_to("B2", (1, 1)).kind, Kind::Slide { range: 2 });
        assert_eq!(step_to("Q7", (-1, 1)).kind, Kind::Slide { range: 7 });
        assert_eq!(parse("WW"), parse("R"));
        assert_eq!(parse("FF"), parse("B"));
        assert_eq!(step_to("pR", (0, 1)).kind, Kind::Cannon);
        assert_eq!(step_to("gB", (-1, -1)).kind, Kind::Grasshopper);
        let cannon = parse("mRcpR").unwrap();
        assert_eq!(cannon.len(), 8);
        assert!(cannon.iter().all(|s| s.moves != s.captures));
        assert!(
            cannon
                .iter()
                .all(|s| s.captures == (s.kind == Kind::Cannon))
        );
        let step = step_to("mfW", (0, 1));
        assert!(step.moves && !step.captures);
        assert_eq!(parse("mfW"), parse("fmW"));
        let captures_only = parse("cN").unwrap();
        assert!(captures_only.iter().all(|s| s.captures && !s.moves));
    }

    #[test]
    fn example_pieces_parse() {
        for (betza, count) in [
            ("BN", 12),
            ("RN", 12),
            ("mRcpR", 8),
            ("gRgB", 8),
            ("NN", 8),
            ("mWcF", 8),
        ] {
            assert_eq!(parse(betza).map(|s| s.len()), Ok(count), "{betza}");
        }
    }

    #[test]
    fn rejects_each_explicit_error() {
        use BetzaError::*;
        let cases = [
            ("", Empty),
            ("Wf", MissingAtom { ch: 'f', pos: 1 }),
            ("mc", RepeatedModifier { ch: 'c', pos: 1 }),
            ("hW", UnexpectedChar { ch: 'h', pos: 0 }),
            ("L", UnexpectedChar { ch: 'L', pos: 0 }),
            ("J", UnexpectedChar { ch: 'J', pos: 0 }),
            ("iW", UnexpectedChar { ch: 'i', pos: 0 }),
            ("eW", UnexpectedChar { ch: 'e', pos: 0 }),
            ("W N", UnexpectedChar { ch: ' ', pos: 1 }),
            ("Wé", UnexpectedChar { ch: 'é', pos: 1 }),
            ("W0", InvalidDigit { ch: '0', pos: 1 }),
            ("W8", InvalidDigit { ch: '8', pos: 1 }),
            ("R9", InvalidDigit { ch: '9', pos: 1 }),
            ("W12", InvalidDigit { ch: '2', pos: 2 }),
            ("WW3", InvalidDigit { ch: '3', pos: 2 }),
            ("K2", InvalidDigit { ch: '2', pos: 1 }),
            ("D2", InvalidDigit { ch: '2', pos: 1 }),
            ("3W", InvalidDigit { ch: '3', pos: 0 }),
            ("DD", InvalidDouble { ch: 'D', pos: 1 }),
            ("RR", InvalidDouble { ch: 'R', pos: 1 }),
            ("KK", InvalidDouble { ch: 'K', pos: 1 }),
            ("WR", DuplicateVector { ch: 'R', pos: 1 }),
            ("NnN", DuplicateVector { ch: 'N', pos: 2 }),
            ("fWvW", DuplicateVector { ch: 'W', pos: 3 }),
            ("WmW", DuplicateVector { ch: 'W', pos: 2 }),
            ("RpR", DuplicateVector { ch: 'R', pos: 2 }),
            ("mmW", RepeatedModifier { ch: 'm', pos: 1 }),
            ("npR", RepeatedModifier { ch: 'p', pos: 1 }),
            ("lfW", RepeatedModifier { ch: 'f', pos: 1 }),
            ("sfN", RepeatedModifier { ch: 'f', pos: 1 }),
            ("fffW", RepeatedModifier { ch: 'f', pos: 2 }),
            ("nW", ModifierNotAllowed { ch: 'n', pos: 0 }),
            ("nC", ModifierNotAllowed { ch: 'n', pos: 0 }),
            ("nNN", ModifierNotAllowed { ch: 'n', pos: 0 }),
            ("nN2", ModifierNotAllowed { ch: 'n', pos: 0 }),
            ("pQ", ModifierNotAllowed { ch: 'p', pos: 0 }),
            ("gN", ModifierNotAllowed { ch: 'g', pos: 0 }),
            ("pR3", ModifierNotAllowed { ch: 'p', pos: 0 }),
            ("flK", ModifierNotAllowed { ch: 'f', pos: 0 }),
            ("ffQ", ModifierNotAllowed { ch: 'f', pos: 0 }),
        ];
        for (betza, error) in cases {
            assert_eq!(parse(betza), Err(error), "{betza:?}");
        }
    }

    #[test]
    fn rejects_terms_the_engine_mixes() {
        for (betza, ch, pos) in [
            ("fRbpR", 'R', 4),
            ("fpRbR", 'R', 4),
            ("lRrpR", 'R', 4),
            ("frBflpB", 'B', 6),
            ("fBbgB", 'B', 4),
            ("fpRbgR", 'R', 5),
            ("fW3bpR", 'R', 5),
            ("fpRmbR", 'R', 5),
            ("lQfrgB", 'B', 5),
            ("fpRbnD", 'D', 5),
            ("pRlnD", 'D', 4),
            ("vpRfnD", 'D', 5),
            ("gflBbrnA", 'A', 7),
            ("fNNbnN", 'N', 5),
            ("fN1bnN", 'N', 5),
            ("bnNfsN3", 'N', 5),
            ("fpRbgRvnD", 'R', 5),
        ] {
            assert_eq!(
                parse(betza),
                Err(BetzaError::MixedTerms { ch, pos }),
                "{betza}"
            );
        }
        for betza in [
            "mRcpR",
            "mfpRcbR",
            "fRlpR",
            "vRspR",
            "fpRlgR",
            "pRgB",
            "RpB",
            "BgR",
            "fRbnD",
            "fBbnA",
            "RnD",
            "BnA",
            "mfRcbnD",
            "bpRbnD",
            "pRnD",
            "sgRsnD",
            "vpRfnDbnD",
            "mNNcN",
            "nNpR",
            "NNnZ",
            "fRbW",
            "fWbpR",
            "fDbpR",
        ] {
            assert!(parse(betza).is_ok(), "{betza}");
        }
    }
}
