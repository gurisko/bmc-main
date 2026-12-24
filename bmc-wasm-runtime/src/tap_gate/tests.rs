use super::*;

fn fetch(raw: u32) -> FetchRequestId {
    FetchRequestId::from_wire(raw).expect("BUG: a nonzero id is a fetch id")
}

fn tapped() -> TapGate {
    let mut gate = TapGate::default();
    gate.frame(true);
    gate
}

#[test]
fn a_widget_nobody_tapped_cannot_ask() {
    assert!(!TapGate::default().spend());
}

#[test]
fn a_tap_allows_one_request() {
    let mut gate = tapped();

    assert_eq!([gate.spend(), gate.spend()], [true, false]);
}

#[test]
fn a_tap_is_gone_once_its_frame_is() {
    let mut gate = tapped();
    gate.frame(false);

    assert!(!gate.spend());
}

#[test]
fn a_tap_lasts_through_the_render_that_reads_it() {
    let mut gate = tapped();
    gate.render_started();

    assert!(gate.spend());
}

#[test]
fn a_tap_left_through_a_render_without_a_tree_is_dropped() {
    let mut gate = tapped();
    gate.render_started();
    gate.render_started();

    assert!(!gate.spend());
}

#[test]
fn a_fetch_started_without_a_tap_cannot_install() {
    let mut gate = TapGate::default();
    gate.fetch_started(fetch(1), |_| true);

    assert!(!gate.spend_fetch(fetch(1)));
}

#[test]
fn a_fetch_started_on_a_tap_installs_after_the_tap_is_gone() {
    let mut gate = tapped();
    gate.fetch_started(fetch(1), |_| true);
    gate.frame(false);

    assert!(gate.spend_fetch(fetch(1)));
}

#[test]
fn a_tap_spent_through_its_fetch_allows_no_other_request() {
    let mut gate = tapped();
    gate.fetch_started(fetch(1), |_| true);
    gate.fetch_started(fetch(2), |_| true);

    assert_eq!(
        [
            gate.spend_fetch(fetch(1)),
            gate.spend_fetch(fetch(2)),
            gate.spend()
        ],
        [true, false, false]
    );
}

#[test]
fn a_fetch_installs_only_once() {
    let mut gate = tapped();
    gate.fetch_started(fetch(1), |_| true);

    assert_eq!(
        [gate.spend_fetch(fetch(1)), gate.spend_fetch(fetch(1))],
        [true, false]
    );
}

#[test]
fn a_fetch_whose_body_is_gone_is_forgotten() {
    let mut gate = tapped();
    gate.fetch_started(fetch(1), |_| true);
    gate.frame(true);
    gate.fetch_started(fetch(2), |_| false);

    assert!(!gate.fetches.contains_key(&fetch(1)));
}
