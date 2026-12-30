use super::ObjectOrigin;
use crate::{LinkError, error};
use scoop_lir::LirTargetProfile;
use scoop_wire::Digest256;
use std::borrow::Cow;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub(crate) enum ObjectBytes<'a> {
    Artifact {
        artifact: &'a scoop_slib::ProgramLinkArtifact,
        member: scoop_slib::SlibMemberId,
    },
    Instance {
        artifact: &'a scoop_slib::ProgramLinkArtifact,
        member: scoop_slib::SlibMemberId,
        owner: scoop_identity::ConeIdentity,
        fixups: Vec<(String, super::instance::Binding)>,
    },
    Native {
        file: Arc<[u8]>,
        range: Range<usize>,
    },
    File {
        path: PathBuf,
    },
}

#[derive(Clone)]
pub(crate) struct InputObject<'a> {
    pub origin: ObjectOrigin,
    pub bytes: ObjectBytes<'a>,
    pub digest: Digest256,
}
impl InputObject<'_> {
    pub fn digest(&self) -> Digest256 {
        self.digest
    }

    pub fn read_bytes(&self, target: LirTargetProfile) -> Result<Cow<'_, [u8]>, LinkError> {
        let bytes = match &self.bytes {
            ObjectBytes::Artifact { artifact, member } => Cow::Borrowed(
                artifact
                    .object_bytes(*member)
                    .map_err(|cause| error(cause.code(), cause))?,
            ),
            ObjectBytes::Instance {
                artifact,
                member,
                owner,
                fixups,
            } => Cow::Owned(super::instance::bind(
                artifact
                    .object_bytes(*member)
                    .map_err(|cause| error(cause.code(), cause))?,
                *owner,
                fixups,
            )?),
            ObjectBytes::Native { file, range } => Cow::Borrowed(&file[range.clone()]),
            ObjectBytes::File { path } => Cow::Owned(
                std::fs::read(path)
                    .map_err(|cause| error(scoop_source::DiagnosticCode::E2201, cause))?,
            ),
        };
        crate::native_archive::prepare_object(target, bytes)
    }
}
