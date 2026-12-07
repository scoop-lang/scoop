use clap::Args;
use scoop_manifest::package::SubprojectRole;
use scoop_protocol::package::SubprojectSelection;

/// Shared command-line selection for Cone-owned projects.
#[derive(Args, Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[group(id = "subproject_selection", multiple = false)]
pub struct SubprojectArgs {
    /// Select one registered project example.
    #[arg(long, value_name = "NAME")]
    example: Option<String>,
    /// Select all registered examples for the requested target.
    #[arg(long)]
    examples: bool,
    /// Select one registered independent test Cone.
    #[arg(long, value_name = "NAME")]
    test_cone: Option<String>,
    /// Select all registered independent test Cones for the requested target.
    #[arg(long)]
    test_cones: bool,
}

impl SubprojectArgs {
    pub fn selection(&self) -> Option<SubprojectSelection> {
        if self.example.is_some() || self.examples {
            Some(SubprojectSelection {
                role: SubprojectRole::Example,
                name: self.example.clone(),
            })
        } else if self.test_cone.is_some() || self.test_cones {
            Some(SubprojectSelection {
                role: SubprojectRole::TestCone,
                name: self.test_cone.clone(),
            })
        } else {
            None
        }
    }
}
