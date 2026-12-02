//! The closed set of editor workspaces and the document kinds each shows.

#[derive(
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Debug,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum Workspace {
    #[default]
    Browse,
    // ⚠ The aliases are names an earlier build wrote into a layout or a
    // project, read as the workspace that took that work over.
    #[serde(alias = "Geometry")]
    Model,
    #[serde(alias = "Explorer")]
    Texture,
    Animation,
    Particle,
    #[serde(alias = "Text", alias = "Meta")]
    Data,
    /// What a project holds and builds; offered only while a project is open.
    Project,
    /// A clothing pack's garments; offered only while the project holds clothing.
    Wardrobe,
    /// The weapons of a weapon pack; offered only while the project holds weapons.
    Weapons,
    /// The maps of a map pack; offered only while the project holds maps.
    Map,
    /// GTA VI's world flown through; offered while a GTA VI folder is set.
    World,
}

impl Workspace {
    /// Every workspace in the order of the buttons: the neutral Project view first, and the task screens of a kind of content last.
    pub const ALL: [Workspace; 11] = [
        Workspace::Project,
        Workspace::Browse,
        Workspace::Model,
        Workspace::Texture,
        Workspace::Animation,
        Workspace::Particle,
        Workspace::Data,
        Workspace::Wardrobe,
        Workspace::Weapons,
        Workspace::Map,
        Workspace::World,
    ];

    /// What is offered with no project open, which is every workspace but Project.
    pub const WITHOUT_A_PROJECT: [Workspace; 6] = [
        Workspace::Browse,
        Workspace::Model,
        Workspace::Texture,
        Workspace::Animation,
        Workspace::Particle,
        Workspace::Data,
    ];

    /// Whether the screen is about the open project and not about a document: the Project workspace and every task screen, which are offered only while a project is open.
    pub fn needs_a_project(self) -> bool {
        self == Workspace::Project || self.is_task_screen()
    }

    pub fn for_kind(kind: crate::state::DocumentKind) -> Workspace {
        kind.info().workspace
    }

    pub fn handles_kind(self, kind: crate::state::DocumentKind) -> bool {
        use crate::state::DocumentKind;
        // ⚠ No document is edited on the Project workspace or a task screen: opening one moves to the workspace that suits its kind.
        if self.needs_a_project() {
            return false;
        }
        match self {
            Workspace::Browse => matches!(
                kind,
                DocumentKind::Rpf
                    | DocumentKind::Rpf9
                    | DocumentKind::GameRoot
                    | DocumentKind::Folder
                    | DocumentKind::Bik
                    | DocumentKind::Hex
                    | DocumentKind::Compare
                    | DocumentKind::Registered(_)
            ),
            Workspace::Particle => matches!(kind, DocumentKind::Ypt),
            Workspace::Texture => matches!(
                kind,
                DocumentKind::Ytd
                    | DocumentKind::Ypt
                    | DocumentKind::Ydr
                    | DocumentKind::Ydd
                    | DocumentKind::Yft
                    | DocumentKind::Dds
                    | DocumentKind::Ttpf
                    | DocumentKind::Gta6Drawable
                    | DocumentKind::HeightMap
                    | DocumentKind::WaterMap
                    | DocumentKind::WorldBlanket
                    | DocumentKind::NavPrecalc
            ),
            Workspace::Model => matches!(
                kind,
                DocumentKind::Ydr
                    | DocumentKind::Ydd
                    | DocumentKind::Yft
                    | DocumentKind::Ybn
                    | DocumentKind::Yld
                    | DocumentKind::Ynd
                    | DocumentKind::Ynv
                    | DocumentKind::Fxc
                    | DocumentKind::Gta6Drawable
            ),
            Workspace::Data => matches!(
                kind,
                DocumentKind::Text
                    | DocumentKind::Meta
                    | DocumentKind::Gxt2
                    | DocumentKind::NameTable
                    | DocumentKind::Registered(or_io::container::resource::ResourceType::Ysc)
                    | DocumentKind::DatTable
                    | DocumentKind::DistantLights
                    | DocumentKind::Rel
                    | DocumentKind::Gfx
                    | DocumentKind::Awc
                    | DocumentKind::Gta6Text
                    | DocumentKind::Gta6AudioData
                    | DocumentKind::Gta6Save
                    | DocumentKind::Gta6Script
                    | DocumentKind::Compare
            ),
            Workspace::Animation => matches!(
                kind,
                DocumentKind::Ycd
                    | DocumentKind::Yed
                    | DocumentKind::Yfd
                    | DocumentKind::Ypdb
                    | DocumentKind::MoveNetwork
                    | DocumentKind::Gta6Anim
                    | DocumentKind::Gta6Expressions
            ),
            // The Project workspace and the task screens, which return above.
            _ => false,
        }
    }
}
