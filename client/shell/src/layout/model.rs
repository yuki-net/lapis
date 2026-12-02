use super::*;

#[derive(Clone, Debug)]
pub struct DockLayout {
    pub(super) zones: BTreeMap<ZonePosition, Zone>,
    pub(super) next_id: u64,
    pub(crate) bottom_span_left: bool,
    pub(crate) bottom_span_right: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelDrop {
    Into(PanelId),
    IntoZone(ZonePosition),
    Edge { panel: PanelId, edge: PanelEdge },
}

impl Default for DockLayout {
    fn default() -> Self {
        let mut zones = BTreeMap::new();
        for position in POSITIONS {
            zones.insert(position, Zone::new(position));
        }
        assert!(zones.get_mut(&ZonePosition::Main).unwrap().add_panel(
            PanelId::new(1),
            Vec::new(),
            None
        ));
        let id = PanelId::new(2);
        zones.get_mut(&ZonePosition::Left).unwrap().add_panel(
            id,
            vec![PanelTab::tool(crate::ids::VIEW_FILES)],
            None,
        );
        zones
            .get_mut(&ZonePosition::Left)
            .unwrap()
            .finish_transition_immediately();
        Self {
            zones,
            next_id: 3,
            bottom_span_left: false,
            bottom_span_right: false,
        }
    }
}
