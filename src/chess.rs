//! Squares are stored in screen order with White below, from a8 to h1.
//! A screenshot cannot establish castling or en passant rights.
pub const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR";
pub const PIECES: &[u8; 12] = b"PNBRQKpnbrqk";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position(pub [u8; 64]);

pub fn square(name: &[u8]) -> Option<usize> {
    match name {
        [f @ b'a'..=b'h', r @ b'1'..=b'8'] => Some(((b'8' - r) * 8 + (f - b'a')) as usize),
        _ => None,
    }
}

impl Position {
    pub fn parse(fen: &str) -> Option<Self> {
        let mut board = [b'.'; 64];
        let mut ranks = fen.split_whitespace().next()?.split('/');
        for row in board.as_chunks_mut::<8>().0 {
            let mut col = 0;
            for p in ranks.next()?.bytes() {
                if (b'1'..=b'8').contains(&p) {
                    col += (p - b'0') as usize;
                } else if PIECES.contains(&p) {
                    *row.get_mut(col)? = p;
                    col += 1;
                } else {
                    return None;
                }
                if col > 8 {
                    return None;
                }
            }
            if col != 8 {
                return None;
            }
        }
        ranks.next().is_none().then_some(Self(board))
    }

    pub fn placement(&self) -> String {
        let mut out = String::with_capacity(72);
        for row in self.0.as_chunks::<8>().0 {
            if !out.is_empty() {
                out.push('/');
            }
            let mut empty = 0;
            for &piece in row {
                if piece == b'.' {
                    empty += 1;
                    continue;
                }
                if empty > 0 {
                    out.push((b'0' + empty) as char);
                    empty = 0;
                }
                out.push(piece as char);
            }
            if empty > 0 {
                out.push((b'0' + empty) as char);
            }
        }
        out
    }

    pub fn fen(&self, white: bool) -> String {
        format!(
            "{} {} - - 0 1",
            self.placement(),
            if white { 'w' } else { 'b' }
        )
    }

    pub fn orient(mut self, previous: Option<Self>) -> (Self, bool) {
        let mut count = [0u32; 2];
        let mut sum = [0u32; 2];
        for (i, &p) in self.0.iter().enumerate().filter(|&(_, &p)| p != b'.') {
            let side = p.is_ascii_lowercase() as usize;
            count[side] += 1;
            sum[side] += (i / 8) as u32;
        }
        let mut normal = sum[0] * count[1] >= sum[1] * count[0];
        if let Some(old) = previous {
            let diff = |mask| (0..64).filter(|&i| self.0[i ^ mask] != old.0[i]).count();
            let (a, b) = (diff(0), diff(63));
            if a.min(b) <= 6 {
                normal = a <= b;
            }
        }
        if !normal {
            self.0.reverse();
        }
        (self, normal)
    }

    fn king(&self, white: bool) -> Option<usize> {
        self.0
            .iter()
            .position(|&p| p == if white { b'K' } else { b'k' })
    }
    pub fn valid(&self, white: bool) -> bool {
        let mut kings = [0; 2];
        let mut pawns = [0; 2];
        let mut count = [0; 2];
        for (i, &p) in self.0.iter().enumerate() {
            if p == b'.' {
                continue;
            }
            let side = p.is_ascii_lowercase() as usize;
            count[side] += 1;
            match p.to_ascii_lowercase() {
                b'k' => kings[side] += 1,
                b'p' => {
                    if !(8..56).contains(&i) {
                        return false;
                    }
                    pawns[side] += 1;
                }
                b'n' | b'r' | b'q' | b'b' => {}
                _ => return false,
            }
        }
        kings == [1, 1]
            && count.iter().all(|&n| n <= 16)
            && pawns.iter().all(|&n| n <= 8)
            && !self.in_check(!white)
    }
    fn in_check(&self, white: bool) -> bool {
        let Some(target) = self.king(white) else {
            return true;
        };
        self.0.iter().enumerate().any(|(i, &p)| {
            p != b'.' && p.is_ascii_uppercase() != white && self.reaches(i, target, true)
        })
    }

    fn reaches(&self, from: usize, to: usize, attack: bool) -> bool {
        if from == to {
            return false;
        }
        let p = self.0[from];
        let dr = (to / 8) as i32 - (from / 8) as i32;
        let dc = (to % 8) as i32 - (from % 8) as i32;
        let (r, c) = (dr.abs(), dc.abs());
        match p.to_ascii_lowercase() {
            b'p' => {
                let step = if p == b'P' { -1 } else { 1 };
                if attack || c == 1 {
                    return dr == step && c == 1 && (attack || self.0[to] != b'.');
                }
                return c == 0
                    && self.0[to] == b'.'
                    && (dr == step
                        || (dr == step * 2
                            && from / 8 == if step < 0 { 6 } else { 1 }
                            && self.0[(from + to) / 2] == b'.'));
            }
            b'n' => return r * c == 2,
            b'k' => return r.max(c) == 1,
            b'b' if r == c => {}
            b'r' if r * c == 0 => {}
            b'q' if r * c == 0 || r == c => {}
            _ => return false,
        }
        let step = dr.signum() * 8 + dc.signum();
        (1..r.max(c)).all(|i| self.0[(from as i32 + i * step) as usize] == b'.')
    }

    fn can_move(&self, from: usize, to: usize, white: bool) -> bool {
        let (p, t) = (self.0[from], self.0[to]);
        if p == b'.'
            || p.is_ascii_uppercase() != white
            || (t != b'.' && (t.is_ascii_uppercase() == white || t.eq_ignore_ascii_case(&b'k')))
            || !self.reaches(from, to, false)
        {
            return false;
        }
        // Promotion type cannot affect whether our own king is attacked.
        let mut after = *self;
        after.0[from] = b'.';
        after.0[to] = p;
        !after.in_check(white)
    }
    pub fn legal(&self, uci: &str, white: bool) -> bool {
        let m = uci.as_bytes();
        if !matches!(m.len(), 4 | 5) {
            return false;
        }
        let (Some(from), Some(to)) = (square(&m[..2]), square(&m[2..4])) else {
            return false;
        };
        let promotes = self.0[from].eq_ignore_ascii_case(&b'p') && !(8..56).contains(&to);
        promotes == (m.len() == 5)
            && (!promotes || b"qrbn".contains(&m[4]))
            && self.can_move(from, to, white)
    }
    pub fn has_move(&self, white: bool) -> bool {
        (0..64).any(|from| {
            self.0[from] != b'.'
                && self.0[from].is_ascii_uppercase() == white
                && (0..64).any(|to| self.can_move(from, to, white))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pos(s: &str) -> Position {
        Position::parse(s).unwrap()
    }
    #[test]
    fn legality() {
        let b = pos(START);
        assert_eq!(b.placement(), START);
        assert!(b.valid(true) && b.valid(false) && b.legal("e2e4", true) && b.legal("e7e5", false));
        for m in ["e2e5", "e1e3", "e7e5", "a1a8", "e2e4q", "❌x", "z1z2"] {
            assert!(!b.legal(m, true));
        }
        let checked = pos("4k3/8/8/8/8/8/4R3/4K3");
        assert!(!checked.valid(true) && checked.valid(false));
        assert!(!pos("4r1k1/8/8/8/8/8/4R3/4K3").legal("e2a2", true));
        let promotion = pos("4k3/P7/8/8/8/8/8/4K3");
        assert!(promotion.legal("a7a8q", true) && !promotion.legal("a7a8", true));
        assert!(!pos("7k/6Q1/5K2/8/8/8/8/8").has_move(false));
        assert!(!pos("7k/5Q2/6K1/8/8/8/8/8").has_move(false));
        assert!(!pos("4k3/8/8/8/8/8/8/4K2R").legal("e1g1", true));
        assert!(!pos("P3k3/8/8/8/8/8/8/4K3").valid(false));
        assert!(Position::parse("88/8/8/8/8/8/8").is_none());
    }
}
