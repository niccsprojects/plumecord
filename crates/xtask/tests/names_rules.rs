#[path = "../../../modules/user-display/src/presence.rs"]
mod presence;
#[path = "../../../modules/user-display/src/role_art.rs"]
mod role_art;

use presence::{Client, Clients, Dot, Look, People, Sessions};
use role_art::{Role, hex, icon_url};

fn on(pairs: &[(&str, &str)]) -> Clients {
    Clients::read(pairs.iter().copied())
}

#[test]
fn clients_keep_one_order_and_drop_what_is_unknown() {
    let clients = on(&[
        ("vr", "idle"),
        ("mobile", "dnd"),
        ("toaster", "online"),
        ("web", "offline"),
        ("desktop", "online"),
    ]);
    assert_eq!(
        clients.shown().collect::<Vec<_>>(),
        [
            (Client::Desktop, Dot::Online),
            (Client::Mobile, Dot::DoNotDisturb),
            (Client::Vr, Dot::Idle),
        ]
    );
    assert!(on(&[("web", "offline")]).is_empty());
    let shades = [Dot::Online, Dot::Idle, Dot::DoNotDisturb, Dot::Invisible].map(Dot::argb);
    assert!(shades.iter().all(|shade| shade >> 24 == 0xFF));
}

#[test]
fn the_most_present_of_two_sessions_counts() {
    for pairs in [
        [("desktop", "idle"), ("desktop", "online")],
        [("desktop", "online"), ("desktop", "idle")],
    ] {
        assert_eq!(
            on(&pairs).shown().collect::<Vec<_>>(),
            [(Client::Desktop, Dot::Online)]
        );
    }
}

#[test]
fn only_a_change_on_someone_drawn_redraws() {
    let mut people = People::default();
    let desktop = on(&[("desktop", "online")]);
    assert!(!people.set(1, desktop), "nobody drew them yet");
    people.look(1, false);
    assert!(!people.set(1, desktop), "nothing changed");
    assert!(people.set(1, on(&[("mobile", "online")])));
    assert!(people.set(1, Clients::default()));
    assert!(!people.set(1, Clients::default()));
    people.set(1, desktop);
    people.forget_statuses();
    assert_eq!(
        people.look(1, false),
        Look::Nothing,
        "a reconnect starts over"
    );
}

#[test]
fn bots_get_no_icons_and_are_asked_about_once() {
    let mut people = People::default();
    let web = on(&[("web", "online")]);
    people.set(1, web);
    people.set(2, web);
    assert_eq!(people.look(1, false), Look::Ask);
    assert_eq!(people.look(1, false), Look::Ask);
    assert_eq!(people.look(2, false), Look::Ask);
    assert_eq!(people.unsure(10), [1, 2]);
    assert_eq!(people.unsure(10), []);
    people.learn(1, true);
    people.learn(2, false);
    assert_eq!(people.look(1, false), Look::Nothing);
    assert_eq!(people.look(2, false), Look::Clients(web));
    assert_eq!(people.look(3, false), Look::Nothing);
    assert_eq!(people.look(1, true), Look::Clients(web), "asked for");
}

#[test]
fn sessions_stay_with_the_account_they_name() {
    let mut sessions = Sessions::default();
    let desktop = on(&[("desktop", "online")]);
    let both = on(&[("desktop", "online"), ("mobile", "idle")]);
    assert!(!sessions.signed_in(1, "a".to_owned(), desktop));
    assert!(!sessions.signed_in(2, "b".to_owned(), desktop));
    assert_eq!(
        sessions.replace(&["x".to_owned(), "b".to_owned()], both),
        Some(2)
    );
    assert_eq!(sessions.replace(&["x".to_owned()], both), None);
    assert_eq!(sessions.of(1), Some(desktop));
    assert_eq!(sessions.of(2), Some(both));
    assert!(sessions.signed_in(1, "c".to_owned(), both), "a reconnect");
    assert_eq!(sessions.replace(&["a".to_owned()], desktop), None);
}

#[test]
fn a_role_shows_its_color_and_icon() {
    assert_eq!(hex(0x00E9_1E63), "#e91e63");
    assert_eq!(hex(0xF), "#00000f");
    assert_eq!(
        icon_url(7, "abc", "webp"),
        "https://cdn.discordapp.com/role-icons/7/abc.webp?size=512"
    );
    assert_eq!(
        icon_url(7, "abc", "exe"),
        "https://cdn.discordapp.com/role-icons/7/abc.png?size=512"
    );
    let plain = Role {
        color: None,
        icon: None,
    };
    assert!(plain.is_plain());
}
