use super::driver::{Profile, module_root, read_text, resolve_file, resolve_import, resource, source_identifier};
use crate::{
    ModuleSource, Options, Trust,
    screen_build::{CompiledScreen, Input, ScreenHeader},
};
use std::{cell::RefCell, path::Path};

fn source_error(file: &Path, e: std::io::Error) -> String {
    use std::io::ErrorKind;
    let reason = if cfg!(target_os = "macos") {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        match e.kind() {
            ErrorKind::NotFound => format!("The file “{name}” couldn’t be opened because there is no such file."),
            ErrorKind::InvalidData => "The file couldn’t be opened because it isn’t in the correct format.".into(),
            ErrorKind::PermissionDenied => {
                format!("The file “{name}” couldn’t be opened because you don’t have permission to view it.")
            }
            _ => format!("The file “{name}” couldn’t be opened."),
        }
    } else {
        let detail = match e.kind() {
            ErrorKind::NotFound => "The file doesn’t exist.",
            ErrorKind::InvalidData => "The file isn’t in the correct format.",
            ErrorKind::PermissionDenied => "You don’t have permission.",
            ErrorKind::IsADirectory if cfg!(windows) => "You don’t have permission.",
            _ => "(NSCocoaErrorDomain error 256.)",
        };
        format!("The operation could not be completed. {detail}")
    };
    format!("{}: error: {reason}", source_identifier(file))
}

impl Profile {
    pub fn compile_screen(
        &self,
        file: &Path,
        validate: impl FnOnce(&[u8]) -> Result<(), String>,
    ) -> Result<CompiledScreen, String> {
        let absolute = std::path::absolute(file).map_err(|e| format!("{}: error: {e}", file.display()))?;
        let file = absolute.as_path();
        let path = file.canonicalize().map_err(|e| source_error(file, e))?;
        let base = path.parent().ok_or("missing source directory")?;
        let source = read_text(&path, u64::MAX).map_err(|e| source_error(file, e))?;
        let id = source_identifier(&path);
        let inputs = RefCell::new(vec![Input::new(id.as_ref(), Some(&source))]);
        let root = module_root(base);
        let resolve = |name: &str, importer: Option<&str>| -> Result<ModuleSource, String> {
            if let Some(module) = self.host.get(name) {
                return Ok(module.clone());
            }
            let module = resolve_import(root, name, importer, false)?;
            inputs.borrow_mut().push(Input::new(&module.id, Some(&module.text)));
            Ok(module)
        };
        let resources = |name: &str| {
            let text = resource(base, name);
            inputs.borrow_mut().push(Input::new(source_identifier(&base.join(name)), text.as_deref()));
            text
        };
        let assets = |name: &str, importer: Option<&str>| {
            let (id, bytes) = resolve_file(root, name, importer, false)?;
            inputs.borrow_mut().push(Input::binary(id, &bytes));
            Ok(bytes)
        };
        let options = Options {
            trust: Trust::App,
            prelude: self.prelude.as_ref(),
            libraries: &self.libraries,
            resolver: Some(&resolve),
            source_id: Some(&id),
            lints: false,
            pixels: false,
        };
        let mut families = Vec::new();
        let result = crate::codegen::compile(
            &source,
            &options,
            false,
            None,
            Some(&resources),
            Some(&assets),
            crate::codegen::Capture::Families(&mut families),
        );
        let mut output = CompiledScreen { binary: None, header: None, inputs: inputs.into_inner(), families };
        let file_name = source_identifier(file);
        let mut document = match result {
            Ok(compiled) => compiled.document,
            Err(e) if e.module_warnings.is_some() => return Ok(output),
            Err(e) if e.completion.is_some() => return Err(format!("{file_name}: error: {e}")),
            Err(e) => {
                let file = e.file.as_deref().unwrap_or(&file_name);
                return Err(format!("{file}:{}:{}: error: {}", e.line, e.column, e.message));
            }
        };
        if cfg!(target_os = "macos") {
            crate::shader::embed_library(&mut document, &file_name).map_err(|e| format!("{file_name}: error: {e}"))?;
        }
        let bytes = document.encoded().map_err(|e| format!("{file_name}: error: {e}"))?;
        validate(&bytes).map_err(|e| format!("{file_name}: error: {e}"))?;
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        output.header = Some(ScreenHeader::from_meta(name, &document.meta));
        output.binary = Some(bytes);
        Ok(output)
    }
}
