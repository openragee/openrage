//! The fields of the World panel's Selection section that change what is picked: its tool, its position, its turn, its scale and
//! its deletion, each asked of the panel as one edit.

use glam::Vec3;
use or_world::gizmo::Mode;
use or_world::pick::Picked;

use super::world_viewer_plain::{warned, Asked, ViewKeys};
use crate::state::workbench::{pose_of_picked, NoWorldEdit, TypedPose};
use crate::ui::accessible_name::named;
use crate::ui::commands::{self, Action};

/// The position and the turn typed for a selection, until they are applied or the selection stands elsewhere.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Typed {
    /// The address of what they are typed for, and how it stood when they were read from it.
    of: (String, [f32; 8]),
    position: [f32; 3],
    /// Degrees about X, Y and Z, as the Selection section says the rotation.
    turn: [f32; 3],
    /// Across, which a map file states once for X and Y, and up.
    scale: [f32; 2],
}

/// The rotation of `picked` as degrees about X, Y and Z, the turn about Z applied last: what the section says and what its fields take.
pub(super) fn turn_of(rotation: glam::Quat) -> [f32; 3] {
    let (z, y, x) = rotation.to_euler(glam::EulerRot::ZYX);
    [x.to_degrees(), y.to_degrees(), z.to_degrees()]
}

/// The rotation [`turn_of`] says as `degrees`.
pub(super) fn rotation_of([x, y, z]: [f32; 3]) -> glam::Quat {
    let turned = glam::Quat::from_euler(
        glam::EulerRot::ZYX,
        z.to_radians(),
        y.to_radians(),
        x.to_radians(),
    );
    turned.normalize()
}

impl Typed {
    /// The fields as `picked` stands.
    fn read(picked: &Picked) -> Self {
        let pose = pose_of_picked(picked);
        let (position, turn) = (pose.position.to_array(), turn_of(pose.rotation));
        let scale = [pose.scale_xy, pose.scale_z];
        let stood = [
            position[0],
            position[1],
            position[2],
            turn[0],
            turn[1],
            turn[2],
            scale[0],
            scale[1],
        ];
        Self {
            of: (picked.name.address.clone(), stood),
            position,
            turn,
            scale,
        }
    }

    /// The pose typed, with the scales `picked` has.
    fn pose(&self, picked: &Picked) -> or_world::transform::Pose {
        or_world::transform::Pose {
            position: Vec3::from_array(self.position),
            rotation: rotation_of(self.turn),
            ..pose_of_picked(picked)
        }
    }
}

/// The one change that stands `picked` as `fields` state it: every field typed since they were read, as one step; `None` where none was.
fn typed_change(fields: &Typed, picked: &Picked) -> Option<Asked> {
    let stood = Typed::read(picked);
    let (moved, turned, scaled) = (
        fields.position != stood.position,
        fields.turn != stood.turn,
        fields.scale != stood.scale,
    );
    let pose = fields.pose(picked);
    // ⚠ A change of one part asks for that part alone, so the parts not typed stay as the map file states them to the last bit.
    match (moved, turned, scaled) {
        (false, false, false) => None,
        (true, false, false) => Some(Asked::Move(pose.position)),
        (_, true, false) => Some(Asked::Turn(pose.position, pose.rotation)),
        (false, false, true) => Some(Asked::Scale(fields.scale[0], fields.scale[1])),
        (_, _, true) => Some(Asked::Typed(TypedPose {
            position: moved.then_some(pose.position),
            rotation: turned.then_some(pose.rotation),
            scale: Some((fields.scale[0], fields.scale[1])),
        })),
    }
}

/// The tools of the manipulator with the keys `keys` says they are on, the fields that move what is picked and the button that deletes it, greyed with the reason where `refused` gives one.
pub(super) fn change(
    ui: &mut egui::Ui,
    picked: &Picked,
    refused: Option<&NoWorldEdit>,
    typed: &mut Option<Typed>,
    tool: Mode,
    keys: &ViewKeys,
    no_delete: Option<&str>,
) -> Option<Asked> {
    let read = Typed::read(picked);
    // What is selected is another thing, or stands elsewhere than when the fields were read: an edit or an Undo moved it.
    let fields = match typed {
        Some(fields) if fields.of == read.of => fields,
        _ => typed.insert(read),
    };
    let mut asked = None;
    let mut entered = false;
    ui.add_enabled_ui(refused.is_none(), |ui| {
        if let Some(mode) = super::world_viewer_gizmo::tools(ui, tool, &keys.tools) {
            asked = Some(Asked::Tool(mode));
        }
        let mut row = |ui: &mut egui::Ui, label: &str, hint: &str, values: &mut [f32], axes: &[&str], speed: f64| {
            ui.horizontal(|ui| {
                ui.label(label);
                for (value, axis) in values.iter_mut().zip(axes) {
                    let field = ui.add(egui::DragValue::new(value).speed(speed).prefix(format!("{axis} ")));
                    let field = named(field, &format!("{hint} ({axis})"));
                    let by_key = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    entered |= by_key || field.drag_stopped();
                }
            });
        };
        row(
            ui,
            tr!("Position"),
            tr!("Where the object stands, in metres: Enter moves it there, as one step of Undo"),
            &mut fields.position,
            &["X", "Y", "Z"],
            0.05,
        );
        row(
            ui,
            tr!("Turn"),
            tr!("How the object is turned, in degrees about each axis: Enter turns it so, as one step of Undo"),
            &mut fields.turn,
            &["X", "Y", "Z"],
            0.5,
        );
        row(
            ui,
            tr!("Scale"),
            tr!("How large the object is, across and up, where 1 is the model's own size: Enter scales it so, as one step of Undo"),
            &mut fields.scale,
            &["XY", "Z"],
            0.01,
        );
        let delete = ui
            .add_enabled(no_delete.is_none(), egui::Button::new(tr!("Delete")))
            .on_hover_text(keys.delete.unwrap_or(tr!(
                "Takes the object out of its map in the project, with the far models that stood for it alone, as one step of Undo"
            )));
        let delete = match no_delete {
            Some(why) => delete.on_disabled_hover_text(why),
            None => delete,
        };
        if delete.clicked() {
            asked = Some(Asked::Delete);
        }
    });
    if entered {
        asked = typed_change(fields, picked).or(asked);
    }
    match refused {
        Some(NoWorldEdit::NoProject) => {
            warned(
                ui,
                tr!("A project is needed to change the world: a change goes into a project's maps, and the game's own files are never written"),
            );
            ui.horizontal_wrapped(|ui| {
                for action in [Action::NewProject, Action::OpenProject] {
                    let Some(command) = commands::spec(action) else {
                        continue;
                    };
                    if ui.button(crate::i18n::tr(command.label)).clicked() {
                        asked = Some(Asked::Run(action));
                    }
                }
            });
        }
        Some(NoWorldEdit::Said(why)) => warned(ui, why),
        None => {}
    }
    asked
}

/// Do what the fields and the tools of [`change`] asked of what is picked; `false` for anything else asked of the section.
pub(super) fn done(state: &mut crate::state::AppState, asked: &Asked) -> bool {
    match asked {
        Asked::Move(to) => state.move_world_selection(*to),
        Asked::Turn(to, turned) => state.turn_world_selection(*to, *turned),
        Asked::Scale(across, up) => state.scale_world_selection(*across, *up),
        Asked::Typed(typed) => state.place_world_selection(*typed),
        Asked::Tool(mode) => state.workbench.maps.world_tool.mode = *mode,
        Asked::Delete => state.delete_world_selection(),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use or_world::contract::NodeName;
    use or_world::model::{AssetKey, MapId};
    use or_world::streaming::Level;

    use super::*;

    fn picked() -> Picked {
        Picked {
            node: (1, 0),
            map: MapId(1),
            name: NodeName {
                file: "a.map".to_owned(),
                place: 0,
                address: "a.map#0".to_owned(),
                archetype: 7,
                archetype_name: None,
            },
            model: AssetKey(7),
            position: Vec3::new(10.0, 20.0, 30.0),
            rotation: glam::Quat::from_rotation_z(0.3),
            scale: Vec3::new(1.0, 1.0, 1.0),
            sphere: [10.0, 20.0, 30.0, 1.0],
            level: Level::Hd,
            fade: 1.0,
            parent: None,
            distance: 5.0,
            by: or_world::pick::By::Triangles,
            twins: Vec::new(),
        }
    }

    #[test]
    fn every_field_typed_before_one_enter_is_asked_as_one_change_and_one_part_alone_as_that_part() {
        let picked = picked();
        let read = Typed::read(&picked);
        assert!(typed_change(&read, &picked).is_none(), "nothing was typed");

        // A place and a scale typed together: one change that holds both, and no turn, which nobody typed.
        let mut both = read.clone();
        (both.position, both.scale) = ([11.0, 22.0, 33.0], [2.0, 3.0]);
        let Some(Asked::Typed(typed)) = typed_change(&both, &picked) else {
            panic!("a place and a scale typed together are not one change");
        };
        assert_eq!(typed.position, Some(Vec3::new(11.0, 22.0, 33.0)));
        assert_eq!((typed.rotation, typed.scale), (None, Some((2.0, 3.0))));

        // A turn and a scale: the turn typed, and no place.
        let mut turned = read.clone();
        (turned.turn, turned.scale) = ([0.0, 0.0, 90.0], [1.0, 4.0]);
        let Some(Asked::Typed(typed)) = typed_change(&turned, &picked) else {
            panic!("a turn and a scale typed together are not one change");
        };
        let now = typed.rotation.expect("the turn typed");
        assert!(now.dot(rotation_of([0.0, 0.0, 90.0])).abs() > 1.0 - 1e-6);
        assert_eq!((typed.position, typed.scale), (None, Some((1.0, 4.0))));

        // One part typed alone asks for that part alone, so the others stay as the file states them.
        let mut moved = read.clone();
        moved.position[2] = 31.0;
        assert!(matches!(typed_change(&moved, &picked), Some(Asked::Move(to)) if to.z == 31.0));
        let mut scaled = read.clone();
        scaled.scale[1] = 2.0;
        assert!(matches!(
            typed_change(&scaled, &picked),
            Some(Asked::Scale(across, up)) if (across, up) == (1.0, 2.0)
        ));
        let mut place_and_turn = read;
        (place_and_turn.position[0], place_and_turn.turn[2]) = (12.0, 45.0);
        assert!(matches!(
            typed_change(&place_and_turn, &picked),
            Some(Asked::Turn(to, _)) if to.x == 12.0
        ));
    }
}
