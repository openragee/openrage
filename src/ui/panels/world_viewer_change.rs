//! The fields of the World panel's Selection section that change what is picked: its tool, its position, its turn, its scale and
//! its deletion, each asked of the panel as one edit.

use glam::Vec3;
use or_world::gizmo::Mode;
use or_world::pick::Picked;

use super::world_viewer_plain::{warned, Asked};
use crate::state::workbench::{pose_of_picked, NoWorldEdit};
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

/// The tools of the manipulator, the fields that move what is picked and the button that deletes it, greyed with the reason where `refused` gives one.
pub(super) fn change(
    ui: &mut egui::Ui,
    picked: &Picked,
    refused: Option<&NoWorldEdit>,
    typed: &mut Option<Typed>,
    tool: Mode,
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
        if let Some(mode) = super::world_viewer_gizmo::tools(ui, tool) {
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
        let delete = ui.button(tr!("Delete")).on_hover_text(tr!(
            "Takes the object out of its map in the project, with the far models that stood for it alone, as one step of Undo"
        ));
        if delete.clicked() {
            asked = Some(Asked::Delete);
        }
    });
    let stood = Typed::read(picked);
    if entered && fields.scale != stood.scale {
        asked = Some(Asked::Scale(fields.scale[0], fields.scale[1]));
    } else if entered && fields.turn != stood.turn {
        let pose = fields.pose(picked);
        asked = Some(Asked::Turn(pose.position, pose.rotation));
    } else if entered && fields.position != stood.position {
        asked = Some(Asked::Move(Vec3::from_array(fields.position)));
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
