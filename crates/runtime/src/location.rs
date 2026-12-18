use finch_geo::{Gnss, Map, NODE_TTL_S, Point};
use finch_mesh::Position;
use finch_ui::{Event, Fix, Node, Ui};
use heapless::Vec;

#[derive(Default)]
pub(super) struct Location {
    pub gnss: Gnss,
    nodes: Vec<(u32, Point, u64), 16>,
    last_refresh: Option<u64>,
    next_share: u64,
}

impl Location {
    pub fn time(&self, ms: u64) -> finch_aircraft::Time {
        finch_aircraft::Time {
            ms,
            unix_s: self.gnss.fresh_utc(ms / 1000),
        }
    }

    pub fn ingest(&mut self, ui: &mut Ui, now: u64, bytes: &[u8]) {
        let old = self.gnss.last_fix();
        self.gnss.ingest(bytes, now / 1000);
        if old != self.gnss.last_fix() || self.last_refresh.is_none() {
            self.refresh(ui, now);
        }
    }

    pub fn observe(&mut self, ui: &mut Ui, now: u64, from: u32, point: Point) {
        if let Some(index) = self.nodes.iter().position(|n| n.0 == from) {
            self.nodes.remove(index);
        }
        if self.nodes.is_full() {
            self.nodes.remove(0);
        }
        self.nodes.push((from, point, now / 1000)).unwrap();
        if self.last_refresh.is_some() {
            self.refresh(ui, now);
        }
    }

    pub fn tick(&mut self, ui: &mut Ui, now: u64) {
        if self.last_refresh.is_some_and(|s| s != now / 1000) {
            self.refresh(ui, now);
        }
    }

    pub fn refresh(&mut self, ui: &mut Ui, now: u64) {
        let seconds = now / 1000;
        self.last_refresh = Some(seconds);
        while self
            .nodes
            .first()
            .is_some_and(|n| seconds.saturating_sub(n.2) > NODE_TTL_S)
        {
            self.nodes.remove(0);
        }
        let mut nodes = Vec::<Node, 16>::new();
        let fix = if let Some(map) = Map::new(&self.gnss, seconds, 16_000) {
            for &(_, point, received) in &self.nodes {
                let Some(plot) = map.node(point, received) else {
                    continue;
                };
                // Fit the projection to this node before converting pixels back to metres.
                // A fixed 16 km projection would collapse nearby nodes at high zoom.
                let radius = (plot.distance_m + 1).max(125);
                let zoom = Map::new(&self.gnss, seconds, radius).unwrap();
                let plot = zoom.node(point, received).unwrap();
                let metres = |px: u8, center: u8| {
                    (px as i32 - center as i32) * radius as i32 / Map::RADIUS_PX as i32
                };
                nodes
                    .push(Node {
                        east_m: metres(plot.x, Map::CENTER.0),
                        north_m: metres(Map::CENTER.1, plot.y),
                    })
                    .unwrap();
            }
            Fix::Live {
                latitude_e7: map.observer().latitude_i(),
                longitude_e7: map.observer().longitude_i(),
            }
        } else if self.gnss.last_fix().is_some() {
            Fix::Stale
        } else {
            Fix::Searching
        };
        ui.update(Event::Map { fix, nodes: &nodes });
    }

    pub fn position(&mut self, now: u64) -> Option<Position> {
        if now < self.next_share {
            return None;
        }
        let point = self.gnss.fresh_fix(now / 1000)?.point;
        self.next_share = now.saturating_add(300_000);
        Some(Position {
            latitude_i: point.latitude_i(),
            longitude_i: point.longitude_i(),
            altitude: None,
            time: 0,
            precision_bits: 32,
        })
    }
}
