//! Optional native accessibility bridge for Gamewright retained UI scenes.
use accesskit::{
    Action, ActionData, ActionRequest, Live, Node, NodeId, Rect, Role, Toggled, Tree, TreeUpdate,
};
pub use accesskit_winit::{Adapter, Event, WindowEvent};
use std::collections::HashMap;
use world_viewer::widgets::{
    Layout,
    scene::{Navigation, Scene},
};

/// One bridge per window. Node IDs stay stable across redraws and reordering.
#[derive(Default)]
pub struct Bridge {
    ids: HashMap<(String, bool), NodeId>,
    enabled: HashMap<NodeId, Target>,
}

enum Target {
    Button(String),
    Slider(String),
    Tab(String, usize),
}

impl Bridge {
    fn id(&mut self, path: &str, header: bool) -> NodeId {
        let next = NodeId(self.ids.len() as u64 + 1);
        *self.ids.entry((path.into(), header)).or_insert(next)
    }

    /// Call after layout and when the platform requests the initial tree.
    pub fn tree(&mut self, title: &str, scene: &Scene, layout: Layout) -> TreeUpdate {
        let root = NodeId(0);
        let mut window = Node::new(Role::Window);
        window.set_label(title);
        let mut nodes = vec![];
        let mut focus = root;
        let doc = scene.semantics();
        self.enabled.clear();
        for item in doc["nodes"].as_array().unwrap() {
            let path = item["path"].as_str().unwrap();
            if let Some(m) = doc["modal"].as_str() {
                if path != m && !path.strip_prefix(m).is_some_and(|s| s.starts_with('/')) {
                    continue;
                }
            }
            let id = self.id(path, false);
            let role = match item["role"].as_str().unwrap() {
                "button" => Role::Button,
                "checkbox" => Role::CheckBox,
                "meter" => Role::Meter,
                "slider" => Role::Slider,
                "image" => Role::Image,
                "tabs" => Role::TabList,
                "scroll" => Role::ScrollView,
                _ => Role::Label,
            };
            let mut node = Node::new(role);
            let name = item["name"].as_str().unwrap();
            if role == Role::Label {
                node.set_value(name);
                if item["live"] == true {
                    node.set_live(Live::Polite);
                    node.set_live_atomic();
                }
            } else {
                node.set_label(name)
            }
            if let Some(key) = item["shortcut"].as_str() {
                node.set_keyboard_shortcut(key);
            }
            let unit = layout.pixels_per_unit as f64;
            let bounds = |item: &serde_json::Value| {
                let coord = |i: usize, j: usize| item["bounds"][i][j].as_f64().unwrap() * unit;
                let (x, y) = (coord(0, 0), coord(0, 1));
                Rect::new(x, y, x + coord(1, 0), y + coord(1, 1))
            };
            node.set_bounds(bounds(item));
            if let Some(value) = item["value"].as_f64() {
                node.set_numeric_value(value);
                node.set_min_numeric_value(0.);
                node.set_max_numeric_value(item["cap"].as_f64().unwrap());
            }
            if let Some(value) = item["step"].as_f64() {
                node.set_numeric_value_step(value);
            }
            if let Some(checked) = item["checked"].as_bool() {
                node.set_toggled(if checked {
                    Toggled::True
                } else {
                    Toggled::False
                });
            }
            if item["enabled"] == false {
                node.set_disabled();
            } else if matches!(role, Role::Button | Role::CheckBox) {
                node.add_action(Action::Focus);
                node.add_action(Action::Click);
                self.enabled.insert(id, Target::Button(path.into()));
            } else if role == Role::Slider {
                for action in [
                    Action::Focus,
                    Action::Increment,
                    Action::Decrement,
                    Action::SetValue,
                ] {
                    node.add_action(action);
                }
                self.enabled.insert(id, Target::Slider(path.into()));
            }
            if item["focused"] == true {
                focus = id;
            }
            if let Some(tabs) = item["tabs"].as_array() {
                for tab in tabs {
                    let tab_id = self.id(tab["path"].as_str().unwrap(), true);
                    let index = tab["index"].as_u64().unwrap() as usize;
                    let mut header = Node::new(Role::Tab);
                    header.set_bounds(bounds(tab));
                    header.set_label(tab["name"].as_str().unwrap());
                    header.set_selected(tab["selected"] == true);
                    if item["enabled"] == false {
                        header.set_disabled();
                    } else {
                        header.add_action(Action::Click);
                        header.add_action(Action::Focus);
                        self.enabled.insert(tab_id, Target::Tab(path.into(), index));
                    }
                    if item["focused"] == true && tab["selected"] == true {
                        focus = tab_id;
                    }
                    node.push_child(tab_id);
                    nodes.push((tab_id, header));
                }
            }
            window.push_child(id);
            nodes.push((id, node));
        }
        nodes.push((root, window));
        TreeUpdate {
            nodes,
            tree: Some(Tree::new(root)),
            focus,
        }
    }
    pub fn dispatch(&self, s: &mut Scene, request: ActionRequest) -> bool {
        let Some(target) = self.enabled.get(&request.target) else {
            return false;
        };
        match (target, request.action) {
            (Target::Tab(path, index), Action::Click | Action::Focus) => s.select_tab(path, *index),
            (Target::Slider(path) | Target::Button(path), Action::Focus) => s.focus_path(path),
            (Target::Button(path), Action::Click) => {
                s.focus_path(path) && s.navigate(Navigation::Submit)
            }
            (Target::Slider(path), Action::Increment | Action::Decrement) => {
                s.slide_step(path, request.action == Action::Increment)
            }
            (Target::Slider(path), Action::SetValue) => match request.data {
                Some(ActionData::NumericValue(v)) => s.slide_to(path, v as f32),
                _ => false,
            },
            _ => false,
        }
    }
}
#[test]
fn menu_roundtrip() {
    let mut scene = Scene::load(
        env!("CARGO_MANIFEST_DIR"),
        "menu.ui.json",
        &Default::default(),
    )
    .unwrap();
    let layout = Layout::new(960, 600, 1.5);
    scene.layout(layout);
    let mut bridge = Bridge::default();
    let update = bridge.tree("Menu", &scene, layout);
    let (id, node) = update
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Resume"))
        .unwrap();
    assert!(node.bounds().unwrap().width() > 40.);
    let activate = || ActionRequest {
        target: *id,
        action: Action::Click,
        data: None,
    };
    assert!(bridge.dispatch(&mut scene, activate()));
    assert_eq!(scene.events().next().unwrap().path, "menu/resume");
    assert_eq!(bridge.tree("Menu", &scene, layout).focus, *id);
    scene.set_enabled("menu/resume", false).unwrap();
    assert!(!bridge.dispatch(&mut scene, activate()));
}

#[test]
fn native_actions_change_the_scene_and_refresh_the_tree() {
    let mut scene = Scene::load(
        env!("CARGO_MANIFEST_DIR"),
        "menu.ui.json",
        &Default::default(),
    )
    .unwrap();
    let layout = Layout::new(1200, 900, 1.);
    scene.layout(layout);
    let mut bridge = Bridge::default();
    let doc = bridge.tree("Menu", &scene, layout);
    let find = |role| doc.nodes.iter().find(|(_, n)| n.role() == role).unwrap();
    let check = find(Role::CheckBox).0;
    let slider = find(Role::Slider).0;
    assert_eq!(find(Role::Label).1.live(), Some(Live::Polite));
    assert_eq!(find(Role::Slider).1.numeric_value_step(), Some(5.));
    let request = |target, action, data| ActionRequest {
        target,
        action,
        data,
    };
    assert!(bridge.dispatch(&mut scene, request(check, Action::Click, None)));
    assert!(!bridge.dispatch(&mut scene, request(slider, Action::Click, None)));
    assert!(bridge.dispatch(
        &mut scene,
        request(
            slider,
            Action::SetValue,
            Some(ActionData::NumericValue(78.))
        )
    ));
    assert!(bridge.dispatch(&mut scene, request(slider, Action::Increment, None)));
    assert_eq!(
        scene.events().map(|e| e.value.unwrap()).collect::<Vec<_>>(),
        [1., 80., 85.]
    );
    let update = bridge.tree("Menu", &scene, layout);
    assert_eq!(update.focus, slider);
    assert_eq!(
        update
            .nodes
            .iter()
            .find(|(id, _)| *id == check)
            .unwrap()
            .1
            .toggled(),
        Some(Toggled::True)
    );
    assert_eq!(
        update
            .nodes
            .iter()
            .find(|(id, _)| *id == slider)
            .unwrap()
            .1
            .numeric_value(),
        Some(85.)
    );
    scene.set_enabled("menu/volume", false).unwrap();
    assert!(!bridge.dispatch(&mut scene, request(slider, Action::Decrement, None)));
}
