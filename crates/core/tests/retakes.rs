use rusty_core::*;

fn script() -> Script {
    Script {
        id: "s".into(),
        title: "Studio".into(),
        revision: 1,
        slides: vec![
            Slide {
                id: "a".into(),
                title: "First".into(),
                text: "Welcome to our bright green studio".into(),
            },
            Slide {
                id: "b".into(),
                title: "Second".into(),
                text: "This is the next slide".into(),
            },
        ],
    }
}

#[test]
fn take_increments_on_moves_and_rewinds() {
    let mut s = Session::new(script());
    let t0 = s.take;
    s.start();
    s.next();
    assert_eq!(s.take, t0 + 1);
    s.seek(2);
    assert_eq!(s.take, t0 + 2);
    s.retake();
    assert_eq!(s.take, t0 + 3);
}
#[test]
fn retake_mid_read_restarts_slide_reading() {
    let mut s = Session::new(script());
    s.start();
    s.speech("welcome to our bright", true);
    s.retake();
    assert_eq!(s.phase, Phase::Reading);
    assert_eq!(s.tracker.position, None);
    assert_eq!(s.slide_index, 0);
}
#[test]
fn retake_while_paused_stays_paused_at_start() {
    let mut s = Session::new(script());
    s.start();
    s.speech("welcome to our bright", true);
    s.pause();
    s.retake();
    assert_eq!(s.phase, Phase::Paused);
    assert_eq!(s.tracker.position, None);
}
#[test]
fn retake_in_countdown_cancels_it() {
    let mut s = Session::new(script());
    s.start();
    s.speech("welcome to our bright green studio", true);
    assert_eq!(s.phase, Phase::Countdown);
    s.retake();
    assert_eq!(s.phase, Phase::Reading);
    assert_eq!(s.slide_index, 0);
}
#[test]
fn retake_after_finished_reads_last_slide() {
    let mut s = Session::new(script());
    s.start();
    s.next();
    s.speech("this is the next slide", true);
    assert_eq!(s.phase, Phase::Finished);
    s.retake();
    assert_eq!(s.phase, Phase::Reading);
    assert_eq!(s.slide_index, 1);
    assert_eq!(s.tracker.position, None);
}
#[test]
fn stale_take_speech_is_ignored() {
    let mut s = Session::new(script());
    s.start();
    let old = s.take;
    s.retake();
    s.speech_for_take("welcome to our bright green", true, Some(old));
    assert_eq!(s.tracker.position, None);
    s.speech_for_take("welcome to our bright green", true, Some(s.take));
    assert!(s.tracker.position.is_some());
}
#[test]
fn untagged_speech_is_accepted() {
    let mut s = Session::new(script());
    s.start();
    s.speech_for_take("welcome to our bright green", true, None);
    assert!(s.tracker.position.is_some());
}

fn starts(text: &str) -> Vec<usize> {
    sentence_starts(text, &words(text))
}
#[test]
fn abbreviations_verses_and_blank_lines() {
    // dr0 smith1 spoke2 read3 john4 three5 sixteen6 today7 new8 part9 here10
    assert_eq!(
        starts("Dr. Smith spoke. Read John 3:16 today!\n\nnew part here"),
        vec![0, 3, 8]
    );
}
#[test]
fn cue_inside_gap_still_breaks() {
    assert_eq!(starts("Hello there. [pause] Next one"), vec![0, 2]);
}
#[test]
fn lowercase_after_period_is_not_a_start() {
    assert_eq!(starts("We use e.g. this one"), vec![0]);
}
#[test]
fn no_punctuation_is_one_sentence() {
    assert_eq!(starts("just words with no punctuation at all"), vec![0]);
}
fn sentences() -> Session {
    let mut s = Session::new(Script {
        id: "s".into(),
        title: "Sentences".into(),
        revision: 1,
        slides: vec![Slide {
            id: "a".into(),
            title: "A".into(),
            text: "One two three. Four five six. Seven eight nine.".into(),
        }],
    });
    s.start();
    s
}
#[test]
fn back_goes_to_current_sentence_start() {
    let mut s = sentences();
    s.seek(8);
    s.back_sentence();
    assert_eq!(s.tracker.position, Some(5));
}
#[test]
fn back_within_first_two_words_goes_further() {
    let mut s = sentences();
    s.seek(7);
    s.back_sentence();
    assert_eq!(s.tracker.position, Some(2));
}
#[test]
fn back_at_first_sentence_stays_at_zero() {
    let mut s = sentences();
    s.seek(1);
    s.back_sentence();
    assert_eq!(s.tracker.position, None);
}
#[test]
fn back_sentence_bumps_take_and_reads() {
    let mut s = sentences();
    s.seek(8);
    let t = s.take;
    s.back_sentence();
    assert_eq!(s.take, t + 1);
    assert_eq!(s.phase, Phase::Reading);
}
fn unplayable() -> Session {
    Session::new(Script {
        id: "s".into(),
        title: "Empty".into(),
        revision: 1,
        slides: vec![Slide {
            id: "a".into(),
            title: "A".into(),
            text: "[Only a direction]".into(),
        }],
    })
}
#[test]
fn retake_on_wordless_script_stays_finished() {
    let mut s = unplayable();
    assert_eq!(s.phase, Phase::Finished);
    s.retake();
    assert_eq!(s.phase, Phase::Finished);
    s.back_sentence();
    assert_eq!(s.phase, Phase::Finished);
}
#[test]
fn back_sentence_without_punctuation_goes_to_slide_start() {
    let mut s = Session::new(Script {
        id: "s".into(),
        title: "Plain".into(),
        revision: 1,
        slides: vec![Slide {
            id: "a".into(),
            title: "A".into(),
            text: "just words with no punctuation at all".into(),
        }],
    });
    s.start();
    s.seek(4);
    s.back_sentence();
    assert_eq!(s.tracker.position, None);
    assert_eq!(s.phase, Phase::Reading);
}

/// Punctuation or a blank line inside a [cue] is not script text.
#[test]
fn punctuation_inside_a_cue_does_not_end_a_sentence() {
    assert_eq!(starts("We raised [pause 1.5s] $5 million"), vec![0]);
    assert_eq!(starts("and then [beat.] I said so"), vec![0]);
    assert_eq!(starts("He said [look up!] Lord help us"), vec![0]);
    assert_eq!(starts("word [a\n\nb] next"), vec![0]);
    // Real sentence ends and blank lines around a cue still count.
    assert_eq!(starts("end. [x] [y.] Next"), vec![0, 1]);
    assert_eq!(starts("line one\n[pause]\nline two"), vec![0]);
    assert_eq!(starts("para one\n\n[pause]\n\npara two"), vec![0, 2]);
    assert_eq!(starts("One.\n[smile]\nTwo"), vec![0, 1]);
    assert_eq!(starts("open [ bracket. Next one"), vec![0, 2]);
}
/// "no" is an abbreviation only before a number ("No. 5").
#[test]
fn a_sentence_may_end_in_no() {
    assert_eq!(starts("The answer is no. We go on."), vec![0, 4]);
    assert_eq!(starts("I said no! Then left."), vec![0, 3]);
    assert_eq!(starts("No. Not today."), vec![0, 1]);
    assert_eq!(starts("Is it no? 5 people say so."), vec![0, 3]);
    assert_eq!(starts("See No. 5 here"), vec![0]);
    assert_eq!(starts("Track no. 12 is next. Go."), vec![0, 5]);
}
