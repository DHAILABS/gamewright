//! Finite orthogonal tile maps and axial hex grids. One tile is one world unit. Positive Y points down.
mod edit;
pub mod hex;
pub mod layout;
pub use edit::{Change, Editor};
use glam::{UVec2, Vec2};
use gw_scene::{
    Rect, move_disk,
    navigation::{Failure, Navigator},
};

#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Screen position of the top left of cell (0,0), in logical pixels.
    origin: Vec2,
    scale: f32,
}
impl View {
    pub fn new(origin: Vec2, scale: f32) -> Option<Self> {
        (origin.is_finite() && scale.is_finite() && scale > 0.).then_some(Self { origin, scale })
    }
    pub fn screen(self, world: Vec2) -> Vec2 {
        self.origin + world * self.scale
    }
    pub fn world(self, pixel: Vec2) -> Vec2 {
        (pixel - self.origin) / self.scale
    }
    pub fn scale(self) -> f32 {
        self.scale
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Empty,
    TooLarge,
    Ragged { row: usize },
    Unknown { cell: UVec2, symbol: char },
}
pub struct Map<T> {
    size: UVec2,
    cells: Vec<T>,
}
impl<T> Map<T> {
    /// Keep whitespace significant. The callback can also record spawn points.
    pub fn parse(
        text: &str,
        mut tile: impl FnMut(UVec2, char) -> Option<T>,
    ) -> Result<Self, Error> {
        let width = text.lines().next().ok_or(Error::Empty)?.chars().count();
        if width == 0 {
            return Err(Error::Empty);
        }
        let height = text.lines().count();
        if width.max(height) > 1 << 23 || width.checked_mul(height).is_none_or(|n| n > 1 << 24) {
            return Err(Error::TooLarge);
        }
        let mut cells = Vec::with_capacity(width * height);
        for (y, line) in text.lines().enumerate() {
            if line.chars().count() != width {
                return Err(Error::Ragged { row: y });
            }
            for (x, symbol) in line.chars().enumerate() {
                let cell = UVec2::new(x as u32, y as u32);
                cells.push(tile(cell, symbol).ok_or(Error::Unknown { cell, symbol })?);
            }
        }
        Ok(Self {
            size: UVec2::new(width as u32, height as u32),
            cells,
        })
    }
    pub fn size(&self) -> UVec2 {
        self.size
    }
    pub fn cell(&self, p: Vec2) -> Option<UVec2> {
        (p.cmpge(Vec2::ZERO).all() && p.cmplt(self.size.as_vec2()).all()).then(|| p.as_uvec2())
    }
    fn index(&self, p: UVec2) -> Option<usize> {
        p.cmplt(self.size)
            .all()
            .then(|| (p.y * self.size.x + p.x) as usize)
    }
    pub fn get(&self, p: UVec2) -> Option<&T> {
        self.cells.get(self.index(p)?)
    }
    pub fn set(&mut self, p: UVec2, value: T) -> Option<T> {
        let i = self.index(p)?;
        Some(std::mem::replace(&mut self.cells[i], value))
    }
    /// Row-major cells intersecting a half-open screen rectangle, including partial tiles.
    pub fn visible(&self, view: View, min: Vec2, max: Vec2) -> impl Iterator<Item = (UVec2, &T)> {
        let start = view.world(min).floor().as_uvec2().min(self.size);
        let end = if max.cmpgt(min).all() {
            view.world(max).ceil().as_uvec2().min(self.size)
        } else {
            start
        };
        (start.y..end.y).flat_map(move |y| {
            (start.x..end.x).map(move |x| {
                let p = UVec2::new(x, y);
                (p, self.get(p).unwrap())
            })
        })
    }
    /// Immutable collision snapshot. Adjacent horizontal solids share a face.
    pub fn collision(&self, solid: impl Fn(&T) -> bool) -> Collision {
        let mut obstacles = vec![];
        let mut add = |x: f32, y: f32, w: f32, h: f32| {
            let half = Vec2::new(w, h) * 0.5;
            obstacles.push(Rect {
                center: Vec2::new(x, y) + half,
                half,
                axis: Vec2::X,
            })
        };
        let size = self.size.as_vec2();
        add(-1., -1., size.x + 2., 1.);
        add(-1., size.y, size.x + 2., 1.);
        add(-1., 0., 1., size.y);
        add(size.x, 0., 1., size.y);
        for (y, row) in self.cells.chunks_exact(self.size.x as usize).enumerate() {
            let mut start = None;
            for (x, tile) in row.iter().enumerate() {
                if solid(tile) {
                    start.get_or_insert(x);
                } else if let Some(i) = start.take() {
                    add(i as f32, y as f32, (x - i) as f32, 1.);
                }
            }
            if let Some(i) = start {
                add(i as f32, y as f32, (row.len() - i) as f32, 1.);
            }
        }
        Collision { obstacles, size }
    }
}
pub struct Collision {
    obstacles: Vec<Rect>,
    size: Vec2,
}
impl Collision {
    /// Merged wall spans and the four boundaries, in tile units. These are
    /// the same rectangles used for character sliding and route finding.
    pub fn boxes(&self) -> impl Iterator<Item = ([f32; 2], [f32; 2])> + '_ {
        self.obstacles
            .iter()
            .map(|r| (r.center.to_array(), (2. * r.half).to_array()))
    }
    pub fn slide(&self, at: Vec2, delta: Vec2, radius: f32) -> Vec2 {
        if !radius.is_finite() || radius <= 0. {
            return at;
        }
        move_disk(at, delta, radius, self.obstacles.iter().copied())
    }
    pub fn route(
        &self,
        from: Vec2,
        to: Vec2,
        radius: f32,
        budget: usize,
    ) -> Result<Vec<Vec2>, Failure> {
        let nav = Navigator {
            obstacles: &self.obstacles,
            radius,
            spacing: 0.5,
            range: self.size.length().min(2048.),
            max_expansions: budget,
        };
        let land = |p: Vec2| p.cmpge(Vec2::ZERO).all() && p.cmplt(self.size).all();
        // Align the search grid to cell centres even when the pilot stopped
        // off-centre. A start-relative half-tile grid can miss a narrow passage.
        let center = from.floor() + Vec2::splat(0.5);
        if radius >= 0.5
            || from == center
            || nav.clear(from, to, &land)
            || !nav.clear(from, center, &land)
        {
            return nav.route(from, to, land);
        }
        let mut route = nav.route(center, to, land)?;
        if route.len() > 1 && nav.clear(from, route[1], &land) {
            route[0] = from;
        } else {
            route.insert(0, from);
        }
        Ok(route)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{uvec2, vec2};
    #[test]
    fn culling_matches_pick_for_partial_cells() {
        let grid = Map::parse("abcd\r\nefgh\r\nijkl\r\n", |_, c| Some(c)).unwrap();
        let view = View::new(vec2(-20., -15.), 10.).unwrap();
        let draw: String = grid
            .visible(view, Vec2::ZERO, vec2(10., 7.))
            .map(|(p, c)| {
                assert_eq!(
                    grid.cell(view.world(view.screen(p.as_vec2() + Vec2::splat(0.5)))),
                    Some(p)
                );
                *c
            })
            .collect();
        assert_eq!(draw, "gk");
        assert_eq!(grid.cell(vec2(-0.01, 0.)), None);
        assert_eq!(grid.cell(vec2(4., 0.)), None);
        assert!(View::new(Vec2::ZERO, 0.).is_none());
        assert!(
            grid.visible(view, vec2(-100., -100.), vec2(-60., -60.))
                .next()
                .is_none()
        );
    }
    #[test]
    fn off_center_start_can_find_a_one_tile_passage() {
        let grid = Map::parse("..###..\n.......\n..###..", |_, c| Some(c == '#')).unwrap();
        let mask = grid.collision(|t| *t);
        for y in [0.75, 1.25, 2.25] {
            let start = vec2(0.5, y);
            let end = vec2(6.5, 0.5);
            let path = mask.route(start, end, 0.31, 200).unwrap();
            assert_eq!(path[0], start);
            assert_eq!(path.last(), Some(&end));
            for pts in path.windows(2) {
                assert!(mask.slide(pts[0], pts[1] - pts[0], 0.31).distance(pts[1]) < 0.001);
            }
        }
    }
    #[test]
    fn invalid_maps_are_located() {
        assert!(matches!(
            Map::parse("aa\na", |_, _| Some(())),
            Err(Error::Ragged { row: 1 })
        ));
        assert!(
            matches!(Map::parse("ab\ncd",|_,c|(c!='d').then_some(())),Err(Error::Unknown{cell,symbol:'d'}) if cell==UVec2::ONE)
        );
    }
    #[test]
    fn collision_and_routing_share_edits_and_bounds() {
        let mut grid = Map::parse("..#..\n..#..\n..#..\n.....", |_, c| Some(c == '#')).unwrap();
        let (a, b) = (vec2(0.5, 1.5), vec2(4.5, 1.5));
        let mask = grid.collision(|t| *t);
        assert_eq!(mask.obstacles.len(), 7);
        assert!((mask.slide(a, Vec2::X * 90., 0.25).x - 1.75).abs() < 0.001);
        assert!((mask.slide(a, Vec2::NEG_X * 90., 0.25).x - 0.25).abs() < 0.001);
        let path = mask.route(a, b, 0.25, 500).unwrap();
        assert!(path.len() > 2);
        for segment in path.windows(2) {
            assert!(
                mask.slide(segment[0], segment[1] - segment[0], 0.25)
                    .distance(segment[1])
                    < 0.001
            );
        }
        assert_eq!(grid.set(uvec2(2, 1), false), Some(true));
        assert_eq!(
            grid.collision(|t| *t).route(a, b, 0.25, 500).unwrap(),
            [a, b]
        );
    }
}
pub mod lamps;
