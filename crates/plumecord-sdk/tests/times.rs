use plumecord_sdk::TimeStyle;

#[test]
fn a_time_is_asked_for_by_its_style_and_seconds() {
    assert_eq!(TimeStyle::Clock.key(5), "sunbird:time:t:5");
    assert_eq!(TimeStyle::DateAndClock.key(-5), "sunbird:time:M:-5");
    assert_eq!(TimeStyle::Written(b'F').key(0), "sunbird:time:F:0");
}
