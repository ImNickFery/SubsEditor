//! Build script that compiles the declarative Slint UI (`ui/main.slint`).

fn main() {
    slint_build::compile("../../ui/main.slint").expect("failed to compile ui/main.slint");
}
