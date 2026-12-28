#![forbid(unsafe_code)]

use loom_tools::{check::Environment, runner};
use std::fs;

#[test]
fn simulated_pointer_preserves_local_and_window_points() {
    let dir = std::env::temp_dir().join(format!("loom-runner-pointer-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for (name, child, parent, tap, center, menu, menu_center) in [
        (
            "plain",
            "",
            "",
            "160.0, 340.0",
            "200.0, 350.0",
            "160.0, 340.0",
            "200.0, 350.0",
        ),
        (
            "offset",
            ".offset(x: 10, y: 20)",
            "",
            "170.0, 360.0",
            "210.0, 370.0",
            "170.0, 360.0",
            "210.0, 370.0",
        ),
        (
            "scale",
            ".scale(0.5)",
            "",
            "180.0, 345.0",
            "200.0, 350.0",
            "180.0, 345.0",
            "200.0, 350.0",
        ),
        (
            "rotate",
            ".rotation(180)",
            "",
            "240.0, 360.0",
            "200.0, 350.0",
            "240.0, 360.0",
            "200.0, 350.0",
        ),
        (
            "nested",
            ".offset(x: 10, y: 20)",
            ".scale(0.5).offset(x: 5, y: 10)",
            "190.0, 365.0",
            "210.0, 370.0",
            "170.0, 360.0",
            "210.0, 370.0",
        ),
    ] {
        let screen = format!(
            r#"state pos = [-1]
ZStack {{
    Text("target").frame(width: 100, height: 60).id("btn"){child}
        .onTap {{ pos = [x, y, rootX, rootY] }}
}}{parent}.onMenu {{ pos = [x, y, rootX, rootY] }}
"#
        );
        let tests = format!(
            r#"test "tap" {{
    tap("btn", x: 10, y: 20)
    expect(pos == [10.0, 20.0, {tap}])
    tap("btn")
    expect(pos == [50.0, 30.0, {center}])
}}
test "menu on parent" {{
    menu("btn", x: 10, y: 20)
    expect(pos == [{menu}, {tap}])
    menu("btn")
    expect(pos == [{menu_center}, {center}])
}}
"#
        );
        fs::write(dir.join(format!("{name}.loom")), screen).unwrap();
        fs::write(dir.join(format!("{name}.test.loom")), tests).unwrap();
    }
    let report = runner::run(&dir, &Environment::default(), None, None).unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(report.0.len(), 10);
    assert_eq!(report.failed(), 0, "{}", report.summary());
}
