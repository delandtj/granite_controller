//! Commit-confirm in the simulator, on the firmware's own state machine
//! (`granite_core::confirm`): what a revert leaves behind.

use granite_core::api::NetControl as _;
use granite_core::config::Section;
use granite_sim::scenario::Scenario;
use granite_sim::sim::Sim;

fn stage(sim: &mut Sim, topic_root: &str) {
    sim.config.mqtt.topic_root = String::from(topic_root);
    let json = sim.config.section_json(Section::Mqtt).unwrap();
    sim.net.stage_and_apply(Section::Mqtt, &json).unwrap();
}

#[test]
fn a_revert_goes_back_to_the_stored_value_whatever_was_staged_since() {
    let mut sim = Sim::new(Scenario::default(), "", "");
    let hostname = sim.config.net.hostname.clone();
    stage(&mut sim, "good");
    assert_eq!(sim.net.confirm(), Ok(true));
    sim.tick();
    assert!(sim.net.staged().is_none());

    stage(&mut sim, "bad");
    stage(&mut sim, "worse");
    sim.config.net.hostname = String::from("lab");
    let json = sim.config.section_json(Section::Net).unwrap();
    sim.net.stage_and_apply(Section::Net, &json).unwrap();
    assert!(sim.net.revert());
    sim.tick();
    assert_eq!(sim.config.mqtt.topic_root, "good");
    assert_eq!(sim.config.net.hostname, hostname);
    assert!(sim.net.staged().is_none());
    assert_eq!(sim.net.confirm(), Ok(false));
}

#[test]
fn a_change_staged_after_a_revert_stays() {
    let mut sim = Sim::new(Scenario::default(), "", "");
    stage(&mut sim, "bad");
    assert!(sim.net.revert());
    stage(&mut sim, "next");
    sim.tick();
    assert_eq!(sim.config.mqtt.topic_root, "next");
    assert!(sim.net.staged().is_some());
}
