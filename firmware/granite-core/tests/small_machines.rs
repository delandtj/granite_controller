//! Audit F6: the OTA probation, the web servers and the broker session.
//! The old logic was in device code, so these are against the new machines
//! only.

use granite_core::{probation, servers, session};

mod image {
    use super::probation::{Image, ImageAction, ImageEvent, Proofs, Settled, step};

    const ON: Image = Image::Probation { deadline_ms: 600 };

    fn good() -> Proofs {
        Proofs {
            link_hw: true,
            link: true,
            want_broker: true,
            broker: true,
            https: false,
        }
    }

    #[test]
    fn the_ladder() {
        assert!(good().passed().is_some());
        for broken in [
            Proofs {
                link_hw: false,
                ..good()
            },
            Proofs {
                link: false,
                ..good()
            },
            Proofs {
                broker: false,
                ..good()
            },
        ] {
            assert!(broken.passed().is_none(), "{broken:?}");
        }
        let page = Proofs {
            want_broker: false,
            broker: false,
            https: true,
            ..good()
        };
        assert!(page.passed().unwrap().contains("https"));
    }

    #[test]
    fn it_is_confirmed_once_it_is_written() {
        let (image, action) = step(ON, ImageEvent::Tick(good()), 10);
        assert!(matches!(action, Some(ImageAction::Confirm { .. })));
        assert_eq!(image, ON);
        let (image, action) = step(image, ImageEvent::Tick(good()), 20);
        assert!(action.is_some(), "the write failed: again");
        let (image, _) = step(image, ImageEvent::MarkedValid, 30);
        assert_eq!(image, Image::Settled(Settled::Valid));
        assert_eq!(
            step(image, ImageEvent::Tick(Proofs::default()), 10_000),
            (image, None),
            "marked by hand: no deadline any more"
        );
    }

    #[test]
    fn a_failed_image_stays_failed() {
        let (image, action) = step(ON, ImageEvent::Tick(Proofs::default()), 600);
        assert_eq!((image, action), (Image::Failed, Some(ImageAction::RollBack)));
        assert_eq!(
            step(image, ImageEvent::MarkedValid, 601),
            (Image::Failed, None)
        );
        assert_eq!(
            step(image, ImageEvent::Tick(good()), 602),
            (Image::Failed, None)
        );
    }
}

mod web {
    use super::servers::{RETRY_MS, Servers, ServersAction, ServersEvent, step};

    #[test]
    fn a_failed_resume_is_tried_again() {
        let (s, a) = step(Servers::Running, ServersEvent::Pause, 0);
        assert_eq!((s, a), (Servers::Paused, Some(ServersAction::Stop)));
        assert_eq!(step(s, ServersEvent::Tick, 1_000_000), (s, None));
        let (s, a) = step(s, ServersEvent::Start, 0);
        assert_eq!(a, Some(ServersAction::Start));
        let (s, _) = step(s, ServersEvent::Started { ok: false }, 100);
        assert_eq!(step(s, ServersEvent::Tick, 200), (s, None));
        let (s, a) = step(s, ServersEvent::Tick, 100 + RETRY_MS);
        assert_eq!(a, Some(ServersAction::Start));
        assert_eq!(step(s, ServersEvent::Tick, 1_000_000), (s, None), "one at a time");
        let (s, _) = step(s, ServersEvent::Started { ok: true }, 0);
        assert_eq!(s, Servers::Running);
    }

    #[test]
    fn a_pull_that_begins_during_a_start_gets_the_memory() {
        let (s, a) = step(Servers::Starting, ServersEvent::Pause, 0);
        assert_eq!((s, a), (Servers::Paused, None));
        assert_eq!(
            step(s, ServersEvent::Started { ok: true }, 0),
            (Servers::Paused, Some(ServersAction::Stop))
        );
        assert_eq!(
            step(s, ServersEvent::Started { ok: false }, 0),
            (Servers::Paused, None)
        );
    }
}

mod broker {
    use super::session::{Session, SessionAction, SessionLatch, Stage, step};

    #[test]
    fn a_session_is_seen_however_late_the_look() {
        let latch = SessionLatch::new();
        latch.down();
        latch.up();
        let (s, a) = step(Session::default(), latch.get(), 0);
        assert!(s.is_up());
        assert_eq!(a, Some(SessionAction::Opened));
        assert_eq!(step(s, latch.get(), 1), (s, None));
    }

    #[test]
    fn a_session_replaced_between_two_looks_is_a_new_one() {
        let latch = SessionLatch::new();
        latch.up();
        let (s, _) = step(Session::default(), latch.get(), 0);
        latch.down();
        latch.up();
        let (s, a) = step(s, latch.get(), 1);
        assert!(s.is_up());
        assert_eq!(a, Some(SessionAction::Opened));
    }

    #[test]
    fn a_failed_first_attempt_is_reported_once() {
        let latch = SessionLatch::new();
        latch.down();
        let (s, a) = step(Session::default(), latch.get(), 0);
        assert_eq!(a, Some(SessionAction::Lost));
        latch.down();
        assert_eq!(step(s, latch.get(), 1).1, None);
    }

    #[test]
    fn the_ladder_doubles_and_starts_over() {
        let latch = SessionLatch::new();
        latch.up();
        let (s, _) = step(Session::default(), latch.get(), 0);
        latch.down();
        let (mut s, a) = step(s, latch.get(), 0);
        assert_eq!(a, Some(SessionAction::Lost));
        assert_eq!(s.stage, Stage::Waiting { retry_at_ms: 1_000 });
        let mut now_ms = 1_000;
        for wait_s in [2, 4, 8, 16, 32, 60, 60] {
            let (next, a) = step(s, latch.get(), now_ms);
            assert_eq!(a, Some(SessionAction::Reconnect));
            assert_eq!(next.backoff_s, wait_s);
            // The attempt fails: that does not move the ladder.
            latch.down();
            let (next, a) = step(next, latch.get(), now_ms + 1);
            assert_eq!(a, None);
            now_ms += wait_s * 1_000;
            assert_eq!(next.stage, Stage::Waiting { retry_at_ms: now_ms });
            s = next;
        }
        latch.up();
        assert_eq!(step(s, latch.get(), now_ms).0.backoff_s, 1);
    }
}
