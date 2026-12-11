//! PHP `sprintf` placeholders in translated text.

use laravel_rust_gettext::{Arg, Args, sprintf};

fn format(template: &str, args: impl Args) -> String {
    sprintf(template, &args.into_args())
}

#[test]
fn numbered_placeholders_let_a_translation_reorder_its_values() {
    let english = "Welcome back, %1$s! You have %2$d new messages.";
    let german = "%2$d neue Nachrichten warten auf dich, %1$s!";

    assert_eq!(
        format(english, ("Ada", 4)),
        "Welcome back, Ada! You have 4 new messages."
    );
    assert_eq!(
        format(german, ("Ada", 4)),
        "4 neue Nachrichten warten auf dich, Ada!"
    );
    assert_eq!(
        format("%1$s and %1$s again", ["echo"]),
        "echo and echo again"
    );
}

#[test]
fn plain_placeholders_take_values_in_order() {
    assert_eq!(
        format("%s sent %d files to %s", ("Ada", 3, "Grace")),
        "Ada sent 3 files to Grace"
    );
    assert_eq!(
        format("%2$s, then %s and %s", ["a", "b"]),
        "b, then a and b",
        "numbered placeholders don't move the counter"
    );
}

#[test]
fn a_double_percent_is_a_percent_sign() {
    assert_eq!(format("%d%% done", [75]), "75% done");
    assert_eq!(format("100%%", ["unused"]), "100%");
}

#[test]
fn a_missing_value_leaves_the_placeholder_visible() {
    assert_eq!(format("%s and %s", ["one"]), "one and %s");
    assert_eq!(format("%3$s, %1$s", ["one"]), "%3$s, one");
    assert_eq!(format("%d items", ()), "%d items");
    assert_eq!(format("Total: %.2f %s", [12.5]), "Total: 12.50 %s");
}

#[test]
fn values_of_any_common_type() {
    let name = String::from("Ada");
    let args: Vec<Arg> = vec![
        (&name).into(),
        7_u8.into(),
        (-2_i64).into(),
        2.5_f32.into(),
        'x'.into(),
    ];

    assert_eq!(sprintf("%s %d %d %s %s", &args), "Ada 7 -2 2.5 x");
    assert_eq!(format("%s", vec![1_usize]), "1");
    assert_eq!(format("%s-%s", &["a", "b"][..]), "a-b");
}
