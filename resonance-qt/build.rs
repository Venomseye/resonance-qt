use cxx_qt_build::CxxQtBuilder;

/// Headers with QObject classes (run through moc) and plain C++ sources.
const CPP: &[&str] = &[
    "cpp/theme.h",
    "cpp/theme.cpp",
    "cpp/widgets.h",
    "cpp/widgets.cpp",
    "cpp/covers.h",
    "cpp/covers.cpp",
    "cpp/models.h",
    "cpp/models.cpp",
    "cpp/delegates.h",
    "cpp/delegates.cpp",
    "cpp/lyricsview.h",
    "cpp/lyricsview.cpp",
    "cpp/playerbar.h",
    "cpp/playerbar.cpp",
    "cpp/panels.h",
    "cpp/mpris.h",
    "cpp/mainwindow.h",
    "cpp/mainwindow.cpp",
    "cpp/main.cpp",
];

fn main() {
    println!("cargo:rerun-if-changed=resources.qrc");
    println!("cargo:rerun-if-changed=../data/icons");
    let mut b = CxxQtBuilder::new()
        .qt_module("Gui")
        .qt_module("Widgets")
        .qt_module("DBus")
        .file("src/bridge.rs")
        .qrc("resources.qrc")
        .cpp_files(CPP);
    // SAFETY: only adds an include path for our own C++ sources.
    b = unsafe {
        b.cc_builder(|cc| {
            cc.include("cpp");
            cc.flag_if_supported("-std=c++20");
        })
    };
    b.build();
}
