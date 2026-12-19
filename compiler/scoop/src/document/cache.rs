use super::*;
use scoop_wire::{Decoder, Encoder, WireDecode, WireEncode, WireError};

pub(super) struct Entry {
    directory: PathBuf,
}

impl Entry {
    pub fn new(cache: &ArtifactCacheRoot, key: &str) -> Self {
        Self {
            directory: cache.as_path().join("documentation-v6").join(key),
        }
    }

    pub fn input(&self) -> PathBuf {
        self.directory.join("input.json")
    }

    fn record(&self) -> PathBuf {
        self.directory.join("warnings.cbor")
    }

    pub fn ready(&self, programs: &scoop_toolchain::GeneratorPrograms) -> BuildResult<bool> {
        if !self
            .input()
            .try_exists()
            .map_err(|e| io_error(&self.input(), e))?
            || !self
                .record()
                .try_exists()
                .map_err(|e| io_error(&self.record(), e))?
        {
            return Ok(false);
        }
        let record = self.read()?;
        Ok(
            scoop_toolchain::compiler_inputs_current(&record.compiler_inputs)
                && programs
                    .inputs_current(&record.used_generators)
                    .map_err(error)?,
        )
    }

    pub fn lock(&self) -> BuildResult<std::fs::File> {
        std::fs::create_dir_all(&self.directory).map_err(|e| io_error(&self.directory, e))?;
        let path = self.directory.join("build.lock");
        let file = crate::cache::open_build_lock(&path).map_err(|e| io_error(&path, e))?;
        fs4::FileExt::lock(&file).map_err(|e| io_error(&path, e))?;
        Ok(file)
    }

    pub fn read(&self) -> BuildResult<Warnings> {
        let path = self.record();
        let bytes = std::fs::read(&path).map_err(|e| io_error(&path, e))?;
        scoop_wire::decode_canonical(&bytes).map_err(|e| io_error(&path, e))
    }

    pub fn save(
        &self,
        result: &scoop_protocol::ScoopcSuccessV1,
        dependencies: &[StructuredDiagnosticV1],
        dependency_inputs: &[scoop_protocol::CompilerInputV1],
    ) -> BuildResult<()> {
        let documentation = result
            .documentation()
            .ok_or_else(|| error("compiler did not return documentation"))?;
        let mut compiler_inputs = dependency_inputs.to_vec();
        compiler_inputs.extend_from_slice(result.compiler_inputs());
        compiler_inputs.sort();
        compiler_inputs.dedup();
        let warnings = Warnings {
            ordinary: dependencies
                .iter()
                .chain(result.warnings())
                .cloned()
                .collect(),
            documentation: documentation.warnings().to_vec(),
            compiler_inputs,
            used_generators: result.used_generators().to_vec(),
        };
        let path = self.record();
        let bytes = scoop_wire::encode(&warnings).map_err(error)?;
        // Match the compiler's documentation publisher when the installation's
        // cache paths exceed the legacy Windows path limit.
        #[cfg(windows)]
        let directory = std::fs::canonicalize(&self.directory).map_err(|e| io_error(&path, e))?;
        #[cfg(not(windows))]
        let directory = &self.directory;
        let destination = directory.join("warnings.cbor");
        let mut file =
            tempfile::NamedTempFile::new_in(directory).map_err(|e| io_error(&path, e))?;
        std::io::Write::write_all(&mut file, &bytes).map_err(|e| io_error(&path, e))?;
        file.persist(destination).map_err(|e| io_error(&path, e))?;
        Ok(())
    }
}

pub(super) struct Warnings {
    pub ordinary: Vec<StructuredDiagnosticV1>,
    pub documentation: Vec<StructuredDiagnosticV1>,
    pub compiler_inputs: Vec<scoop_protocol::CompilerInputV1>,
    used_generators: Vec<scoop_protocol::GeneratorToolInputV1>,
}

impl WireEncode for Warnings {
    fn encode(&self, encoder: &mut Encoder) -> Result<(), scoop_wire::cbor::EncodeError> {
        encoder.array(4)?;
        for warnings in [&self.ordinary, &self.documentation] {
            encoder.array(warnings.len() as u64)?;
            for warning in warnings {
                warning.encode(encoder)?;
            }
        }
        encoder.array(self.compiler_inputs.len() as u64)?;
        for input in &self.compiler_inputs {
            input.encode(encoder)?;
        }
        encoder.array(self.used_generators.len() as u64)?;
        for input in &self.used_generators {
            input.encode(encoder)?;
        }
        Ok(())
    }
}

impl WireDecode for Warnings {
    fn decode(decoder: &mut Decoder<'_>) -> Result<Self, WireError> {
        let actual = decoder.array()?;
        if actual != 4 {
            return Err(WireError::new(
                scoop_wire::WireErrorKind::InvalidLength {
                    expected: 4,
                    actual,
                },
                decoder.path().clone(),
                Some(decoder.position()),
            ));
        }
        Ok(Self {
            ordinary: decoder.decode_array(|d, _| StructuredDiagnosticV1::decode(d))?,
            documentation: decoder.decode_array(|d, _| StructuredDiagnosticV1::decode(d))?,
            compiler_inputs: decoder
                .decode_array(|d, _| scoop_protocol::CompilerInputV1::decode(d))?,
            used_generators: decoder
                .decode_array(|d, _| scoop_protocol::GeneratorToolInputV1::decode(d))?,
        })
    }
}
