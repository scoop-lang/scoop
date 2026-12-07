use clap::ValueEnum;

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Template {
    Counter,
    Ui,
}

impl Template {
    pub fn source(self) -> &'static str {
        match self {
            Self::Counter => include_str!("../templates/app.scoop"),
            Self::Ui => include_str!("../templates/ui/app.scoop"),
        }
    }

    pub fn files(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Counter => &[
                (
                    "hmos/entry/src/main/ets/entryability/EntryAbility.ets",
                    include_str!("../templates/EntryAbility.ets"),
                ),
                (
                    "hmos/entry/src/main/ets/pages/Index.ets",
                    include_str!("../templates/Index.ets"),
                ),
                (
                    "hmos/entry/src/main/cpp/bridge.cpp",
                    include_str!("../templates/bridge.cpp"),
                ),
                (
                    "hmos/entry/src/main/cpp/AppApi.h",
                    include_str!("../templates/AppApi.h"),
                ),
                (
                    "hmos/entry/src/main/cpp/CMakeLists.txt",
                    include_str!("../templates/CMakeLists.txt"),
                ),
                (
                    "hmos/entry/src/main/cpp/types/libscoop_bridge/index.d.ts",
                    "export const value: () => number;\nexport const increment: () => number;\n",
                ),
            ],
            Self::Ui => &[
                ("src/host.scoop", include_str!("../templates/ui/host.scoop")),
                (
                    "hmos/entry/src/main/ets/entryability/EntryAbility.ets",
                    include_str!("../templates/ui/EntryAbility.ets"),
                ),
                (
                    "hmos/entry/src/main/ets/pages/Index.ets",
                    include_str!("../templates/ui/Index.ets"),
                ),
                (
                    "hmos/entry/src/main/ets/HostWindow.ets",
                    include_str!("../templates/ui/HostWindow.ets"),
                ),
                (
                    "hmos/entry/src/main/cpp/bridge.cpp",
                    include_str!("../templates/ui/bridge.cpp"),
                ),
                (
                    "hmos/entry/src/main/cpp/AppApi.h",
                    include_str!("../templates/ui/AppApi.h"),
                ),
                (
                    "hmos/entry/src/main/cpp/CMakeLists.txt",
                    include_str!("../templates/ui/CMakeLists.txt"),
                ),
                (
                    "hmos/entry/src/main/cpp/types/libscoop_bridge/index.d.ts",
                    include_str!("../templates/ui/index.d.ts"),
                ),
            ],
        }
    }
}
