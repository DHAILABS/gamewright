//! Transactional multi-cell layouts for storage, crafting and placement tools.
//! Positive Y points down. Stock limits count pieces, independent of footprint.
use glam::UVec2;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece<K> {
    pub key: K,
    pub anchor: UVec2,
    pub rotated: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    pub size: UVec2,
    pub stock: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidSize,
    Unknown,
    Unavailable,
    Outside,
    Blocked(UVec2),
    Occupied(UVec2),
    Missing,
}
pub struct Board<K> {
    size: UVec2,
    blocked: Vec<bool>,
    specs: BTreeMap<K, Spec>,
    pieces: Vec<Piece<K>>,
    history: Vec<Vec<Piece<K>>>,
    redo: Vec<Vec<Piece<K>>>,
}
impl<K: Ord + Clone> Board<K> {
    pub fn new(
        size: UVec2,
        blocked: impl IntoIterator<Item = UVec2>,
        specs: BTreeMap<K, Spec>,
    ) -> Result<Self, Error> {
        let area = u64::from(size.x) * u64::from(size.y);
        if !(1..=65536).contains(&area) || specs.values().any(|s| s.size.min_element() == 0) {
            return Err(Error::InvalidSize);
        }
        let mut mask = vec![false; area as usize];
        for cell in blocked {
            if !cell.cmplt(size).all() {
                return Err(Error::Outside);
            }
            mask[(cell.y * size.x + cell.x) as usize] = true;
        }
        Ok(Self {
            size,
            blocked: mask,
            specs,
            pieces: vec![],
            history: vec![],
            redo: vec![],
        })
    }
    pub fn size(&self) -> UVec2 {
        self.size
    }
    /// More kinds of pieces, or others in stock. What lies on the board and its history stay.
    pub fn supply(&mut self, specs: impl IntoIterator<Item = (K, Spec)>) {
        self.specs.extend(specs)
    }
    pub fn pieces(&self) -> &[Piece<K>] {
        &self.pieces
    }
    pub fn remaining(&self, key: &K) -> u32 {
        self.specs.get(key).map_or(0, |s| {
            s.stock
                .saturating_sub(self.pieces.iter().filter(|p| &p.key == key).count() as u32)
        })
    }
    pub fn extent(&self, p: &Piece<K>) -> Option<UVec2> {
        let s = self.specs.get(&p.key)?.size;
        Some(if p.rotated { UVec2::new(s.y, s.x) } else { s })
    }
    pub fn blocked(&self, cell: UVec2) -> bool {
        cell.cmplt(self.size).all() && self.blocked[(cell.y * self.size.x + cell.x) as usize]
    }
    pub fn hit(&self, cell: UVec2) -> Option<usize> {
        self.pieces.iter().position(|piece| {
            cell.cmpge(piece.anchor).all()
                && (cell - piece.anchor)
                    .cmplt(self.extent(piece).unwrap())
                    .all()
        })
    }
    /// Pass a piece index to preview moving or turning an existing piece.
    pub fn check(&self, p: &Piece<K>, replace: Option<usize>) -> Result<(), Error> {
        self.check_on(&self.pieces, p, replace)
    }
    fn check_on(
        &self,
        layout: &[Piece<K>],
        p: &Piece<K>,
        replace: Option<usize>,
    ) -> Result<(), Error> {
        let dim = self.extent(p).ok_or(Error::Unknown)?;
        if replace.is_some_and(|i| i >= layout.len()) {
            return Err(Error::Missing);
        }
        if dim.cmpgt(self.size).any() || p.anchor.cmpgt(self.size - dim).any() {
            return Err(Error::Outside);
        }
        let end = p.anchor + dim;
        let mut used = 0;
        for (i, q) in layout.iter().enumerate() {
            if Some(i) == replace {
                continue;
            }
            used += u32::from(q.key == p.key);
            let start = p.anchor.max(q.anchor);
            if start
                .cmplt(end.min(q.anchor + self.extent(q).unwrap()))
                .all()
            {
                return Err(Error::Occupied(start));
            }
        }
        if used >= self.specs[&p.key].stock {
            return Err(Error::Unavailable);
        }
        for y in p.anchor.y..end.y {
            for x in p.anchor.x..end.x {
                let cell = UVec2::new(x, y);
                if self.blocked(cell) {
                    return Err(Error::Blocked(cell));
                }
            }
        }
        Ok(())
    }
    fn commit(&mut self, next: Vec<Piece<K>>) {
        if self.pieces == next {
            return;
        }
        if self.history.len() >= 64 {
            self.history.remove(0);
        }
        self.history.push(std::mem::replace(&mut self.pieces, next));
        self.redo.clear()
    }
    pub fn place(&mut self, p: Piece<K>, replace: Option<usize>) -> Result<(), Error> {
        self.check(&p, replace)?;
        let mut next = self.pieces.clone();
        if let Some(i) = replace {
            next[i] = p
        } else {
            next.push(p)
        }
        self.commit(next);
        Ok(())
    }
    pub fn remove(&mut self, cell: UVec2) -> Result<(), Error> {
        let i = self.hit(cell).ok_or(Error::Missing)?;
        let mut next = self.pieces.clone();
        next.remove(i);
        self.commit(next);
        Ok(())
    }
    /// Validate the whole replacement before changing selection history.
    pub fn restore(&mut self, next: Vec<Piece<K>>) -> Result<(), Error> {
        for (i, p) in next.iter().enumerate() {
            self.check_on(&next[..i], p, None)?
        }
        self.commit(next);
        Ok(())
    }
    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo(&mut self) -> bool {
        let Some(before) = self.history.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.pieces, before));
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some(after) = self.redo.pop() else {
            return false;
        };
        self.history
            .push(std::mem::replace(&mut self.pieces, after));
        true
    }
}

#[test]
fn stock_obstacles_rotation_and_transactional_import() {
    use glam::uvec2;
    let mut board = Board::new(
        uvec2(5, 4),
        [uvec2(2, 2)],
        BTreeMap::from([
            (
                1,
                Spec {
                    size: uvec2(2, 1),
                    stock: 1,
                },
            ),
            (
                2,
                Spec {
                    size: uvec2(2, 2),
                    stock: 2,
                },
            ),
        ]),
    )
    .unwrap();
    let piece = |key, x, y, rotated| Piece {
        key,
        anchor: uvec2(x, y),
        rotated,
    };
    board.place(piece(1, 0, 0, false), None).unwrap();
    assert_eq!(board.hit(uvec2(1, 0)), Some(0));
    assert_eq!(
        board.place(piece(1, 3, 0, false), None),
        Err(Error::Unavailable)
    );
    assert_eq!(
        board.place(piece(2, 1, 0, false), None),
        Err(Error::Occupied(uvec2(1, 0)))
    );
    assert_eq!(
        board.place(piece(2, 2, 2, true), None),
        Err(Error::Blocked(uvec2(2, 2)))
    );
    assert_eq!(
        board.place(piece(1, u32::MAX, 0, true), Some(0)),
        Err(Error::Outside)
    );
    board.place(piece(1, 4, 2, true), Some(0)).unwrap();
    assert_eq!(board.hit(uvec2(4, 3)), Some(0));
    board.remove(uvec2(4, 3)).unwrap();
    assert_eq!(board.remaining(&1), 1);
    assert!(board.undo());
    assert!(
        board
            .restore(vec![piece(2, 0, 0, false), piece(2, 1, 0, false)])
            .is_err()
    );
    assert_eq!(board.pieces(), &[piece(1, 4, 2, true)]);
    assert!(board.redo() && board.undo() && board.undo());
    assert_eq!(board.pieces(), &[piece(1, 0, 0, false)]);
    board.restore(vec![]).unwrap();
    assert!(!board.redo());
}
