use super::*;

#[test]
fn linux_cxx_drivers_link_in_the_gnu_environment_independently_of_c_family() {
    for c_driver in ["gcc", "clang"] {
        let c = crate::resolve_linux_c_toolchain(
            scoop_target_data::LINUX_X86_64_GNU,
            Some(Path::new(c_driver)),
            None,
        )
        .unwrap();
        for cxx_driver in ["g++", "clang++"] {
            let cxx = ValidatedCxxToolchain::resolve_with(&c, Some(Path::new(cxx_driver))).unwrap();
            let link = crate::ValidatedFinalLinkProfile::from_tools(
                c.clone(),
                &crate::FinalLinkOptions::default(),
                Some(cxx.clone()),
            )
            .unwrap();
            let directory = tempfile::tempdir().unwrap();
            let source = directory.path().join("main.cpp");
            let object = directory.path().join("main.o");
            let executable = directory.path().join("program");
            std::fs::write(
                &source,
                r#"#include <dlfcn.h>
#include <stdexcept>
#include <string>
int main() {
    void *handle = dlopen(nullptr, RTLD_NOW);
    if (!handle || dlclose(handle) != 0) return 1;
    try {
        throw std::runtime_error(std::string("cxx passed"));
    } catch (const std::exception &e) {
        return std::string(e.what()) != "cxx passed";
    }
}
"#,
            )
            .unwrap();
            run(cxx
                .command(&c)
                .args(["-O2", "-c"])
                .arg(source)
                .arg("-o")
                .arg(&object))
            .unwrap();
            let crate::ValidatedFinalLinkProfile::Linux(linux) = link else {
                panic!("expected Linux profile")
            };
            let mut command = linux.command(directory.path(), &executable).unwrap();
            command.arg(object);
            linux.append_system_libraries(&mut command);
            assert!(command.get_args().any(|arg| arg == "-ldl"));
            assert!(linux.elf_inputs().system_paths.iter().any(|path| {
                path.file_name()
                    .is_some_and(|name| name == "libdl.a" || name == "libdl.so")
            }));
            run(&mut command).unwrap();
            run(&mut Command::new(executable)).unwrap();
        }
    }
}
