//! The two tag rules: a session within its person's clearance, and on an engine of exactly its
//! label.

use policy::{Denial, Label};

#[test]
fn a_session_is_usable_only_within_its_persons_clearance() {
    let clearance = Label::new(["finance", "legal"]);

    for usable in [Label::public(), Label::new(["finance"]), clearance.clone()] {
        assert_eq!(policy::within_clearance(&usable, &clearance), Ok(()));
    }
    assert_eq!(
        policy::within_clearance(&Label::new(["finance", "hr"]), &clearance),
        Err(Denial::LabelExceedsClearance {
            requested: Label::new(["finance", "hr"]),
            clearance,
        })
    );
}

#[test]
fn an_engine_serves_only_sessions_of_exactly_its_label() {
    let engine = Label::new(["finance", "legal"]).meet(&Label::new(["finance", "hr", "legal"]));

    assert_eq!(engine, Label::new(["finance", "legal"]));
    assert_eq!(
        policy::serves(&Label::new(["legal", "finance"]), &engine),
        Ok(())
    );
    for other in [
        Label::new(["finance"]),
        Label::new(["finance", "hr", "legal"]),
        Label::public(),
    ] {
        assert_eq!(
            policy::serves(&other, &engine),
            Err(Denial::DeploymentServesOtherLabel)
        );
    }
    assert_eq!(policy::serves(&Label::public(), &Label::public()), Ok(()));
    assert_eq!(
        Label::new(["legal", "finance"]).to_string(),
        "finance,legal"
    );
}
