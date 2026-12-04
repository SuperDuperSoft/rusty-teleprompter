//! Regression tests for audit findings.
use rusty_core::recording::{file_stem, safe_stem};
use rusty_core::*;

fn script(texts: &[&str]) -> Script {
    Script {
        id: "s".into(),
        title: "Audit".into(),
        revision: 1,
        slides: texts
            .iter()
            .enumerate()
            .map(|(i, t)| Slide {
                id: format!("slide{i}"),
                title: String::new(),
                text: (*t).into(),
            })
            .collect(),
    }
}
fn two() -> Script {
    script(&["Welcome to our bright green studio", "This is the next slide"])
}
fn texts(text: &str) -> Vec<String> {
    words(text).into_iter().map(|w| w.text).collect()
}

#[test]
fn unclosed_bracket_does_not_swallow_the_script() {
    let w = texts("Costs rose [see chart. More text here.\n\nAnother paragraph. [pause] and then");
    assert_eq!(
        w,
        ["costs", "rose", "see", "chart", "more", "text", "here", "another", "paragraph", "and", "then"]
    );
    // Closed cues still work, across lines too.
    assert_eq!(texts("One [look\nup] two"), ["one", "two"]);
}

#[test]
fn a_cue_inside_a_cue_is_still_not_read() {
    // As before the unclosed-bracket fix: the outer direction stays hidden.
    assert_eq!(texts("Hello [pause [2s]] world"), ["hello", "world"]);
    assert_eq!(texts("Hello [look at [camera] now] world"), ["hello", "world"]);
    // An unclosed '[' is still plain text, also before a nested cue.
    assert_eq!(
        texts("Costs rose [see chart. More [pause [2s]] and then [smile] done"),
        ["costs", "rose", "see", "chart", "more", "and", "then", "done"]
    );
    assert_eq!(texts("One [two [three four"), ["one", "two", "three", "four"]);
}

#[test]
fn every_cleaned_up_context_word_is_counted() {
    // Two words of the earlier utterances are cleaned away at once, the
    // second right before the new word: the new word must still be heard.
    let mut t = Tracker::new("A hundred and five people came at six o'clock today");
    t.seek(7);
    t.accept("hundred and", true);
    t.accept("ten hundred and", true);
    assert_eq!(t.position, Some(6));
    t.accept("six", true);
    assert_eq!(t.position, Some(7));
}

#[test]
fn restore_after_a_finished_slide_opens_the_next_one() {
    let mut s = Session::new(two());
    s.start();
    s.speech("welcome to our bright green studio", true);
    assert_eq!(s.phase, Phase::Countdown);
    let saved = s.position();
    let mut recovered = Session::new(two());
    recovered.restore(&saved);
    assert_eq!(recovered.phase, Phase::Ready);
    assert_eq!(recovered.slide_index, 1);
    assert_eq!(recovered.tracker.position, None);
    // Speech that matches nothing no longer ends a slide.
    recovered.start();
    recovered.speech("hello", true);
    assert_eq!(recovered.phase, Phase::Reading);
    assert_eq!(recovered.slide_index, 1);
}

#[test]
fn restore_at_the_end_of_the_last_slide_stays_there() {
    let mut s = Session::new(two());
    s.next();
    s.seek(usize::MAX);
    let mut recovered = Session::new(two());
    recovered.restore(&s.position());
    assert_eq!(recovered.slide_index, 1);
    assert_eq!(recovered.tracker.position, Some(4));
}

#[test]
fn revision_during_a_paused_countdown_waits_on_the_next_slide() {
    let mut s = Session::new(two());
    s.start();
    s.speech("welcome to our bright green studio", true);
    assert_eq!(s.phase, Phase::Countdown);
    s.pause();
    let mut change = two();
    change.revision = 2;
    assert!(s.apply_revision(change));
    assert_eq!(s.phase, Phase::Paused);
    assert_eq!(s.slide_index, 1);
    assert_eq!(s.tracker.position, None);
    s.start();
    assert_eq!(s.phase, Phase::Reading);
    s.speech("hello", true);
    assert_eq!(s.phase, Phase::Reading);
}

#[test]
fn wordless_final_ends_the_utterance_in_the_tracker() {
    let mut t = Tracker::new("We say thank you");
    t.accept("we say thank you", false);
    assert_eq!(t.position, Some(2), "the last word waits for the hypothesis to hold");
    // The utterance ends with a final that has no words at all.
    t.accept("", true);
    // The same words again are a new utterance, not the old partial holding.
    t.accept("we say thank you", false);
    assert_eq!(t.position, Some(2));
}

#[test]
fn unk_only_final_ends_the_utterance_in_the_session() {
    let mut s = Session::new(script(&["We say thank you", "Next slide here"]));
    s.start();
    s.speech("we say thank you", false);
    assert_eq!(s.tracker.position, Some(2));
    s.speech("[unk]", true);
    s.speech("we say thank you", false);
    assert_eq!(s.tracker.position, Some(2));
    assert_eq!(s.phase, Phase::Reading);
}

#[test]
fn absurd_settings_cannot_overflow_the_time_left() {
    let mut s = Session::new(script(&["one two three", "four five six", "seven eight nine"]));
    s.configure(&Settings {
        countdown_secs: 1e300,
        pre_roll_secs: f64::INFINITY,
        lost_place_secs: f64::NAN,
        lost_hint_popup: true,
        ..Settings::default()
    });
    assert_eq!(s.countdown_ms, 3_600_000);
    assert_eq!(s.pre_roll_ms, 3_600_000);
    assert_eq!(s.lost_after_ms, 0);
    s.configure(&Settings { countdown_secs: -5.0, ..Settings::default() });
    assert_eq!(s.countdown_ms, 0);
    // The fields are public: even the largest values must not panic.
    s.countdown_ms = u64::MAX;
    s.remaining_ms = u64::MAX;
    s.roll_ms = u64::MAX;
    assert_eq!(s.time_left_ms(), u64::MAX);
    s.phase = Phase::Countdown;
    assert_eq!(s.time_left_ms(), u64::MAX);
    let settings = Settings { countdown_secs: 1e300, ..Settings::default() };
    let estimate = script_estimate_ms(&s.script, &settings);
    assert_eq!(estimate, estimate_ms(9, 150.0) + 2 * 3_600_000);
}

#[test]
fn windows_device_names_are_not_file_stems() {
    for name in ["CON", "con", "PRN", "AUX", "NUL", "nul", "COM1", "com9", "COM0", "LPT1", "lpt9", "N:U/L"] {
        assert_eq!(safe_stem(name), None, "{name}");
    }
    for name in ["CONSOLE", "COM10", "COM", "LPTX", "NUL_1", "Nulls"] {
        assert_eq!(safe_stem(name).as_deref(), Some(name));
    }
    // A title is only part of a take's name, so it is kept.
    assert_eq!(file_stem("NUL", "2026-11-05"), "RustyPrompter_NUL_2026-11-05");
}

fn long_slide() -> Script {
    let text: Vec<String> = (0..200).map(|i| format!("word{i}x")).collect();
    script(&[&text.join(" ")])
}

#[test]
fn flow_is_at_the_word_after_a_seek_while_not_reading() {
    let mut s = Session::new(long_slide());
    s.seek(120);
    assert_eq!(s.phase, Phase::Ready);
    assert_eq!(s.cursor(), Some(120));
    assert_eq!(s.flow_after(0), Some((120.0, 0.0)));
    let saved = s.position();
    let mut recovered = Session::new(long_slide());
    recovered.restore(&saved);
    assert_eq!(recovered.flow_after(0), Some((120.0, 0.0)));
    // And back again.
    recovered.seek(10);
    assert_eq!(recovered.flow_after(0), Some((10.0, 0.0)));
}

#[test]
fn first_words_in_an_empty_script_make_it_ready() {
    let mut s = Session::new(script(&[""]));
    assert_eq!(s.phase, Phase::Finished);
    let mut change = script(&["Now there are words"]);
    change.revision = 2;
    assert!(s.apply_revision(change));
    assert_eq!(s.phase, Phase::Ready);
    assert!(s.time_left_ms() > 0);
    s.start();
    assert_eq!(s.phase, Phase::Reading);
}

#[test]
fn repeated_partial_still_votes_a_reread_back() {
    let text = "The quarterly report shows revenue climbing steadily across every region. \
        Our engineering group delivered the platform migration ahead of schedule. \
        Customer satisfaction surveys returned the highest marks we have recorded. \
        Looking forward the board approved expansion into three additional markets.";
    let mut t = Tracker::new(text);
    t.accept(text, true);
    assert_eq!(t.position, Some(t.words.len() - 1));
    t.seek(30);
    let reread = "the quarterly report shows revenue climbing steadily";
    t.accept(reread, false);
    assert_eq!(t.last_outcome, Outcome::Pending);
    assert_eq!(t.position, Some(29));
    t.accept(reread, false);
    assert_eq!(t.last_outcome, Outcome::Back);
    assert_eq!(t.position, Some(6));
}

#[test]
fn kept_alignment_tables_stay_out_of_debug_output() {
    let text: Vec<String> = (0..300).map(|i| format!("word{i}x")).collect();
    let mut t = Tracker::new(&text.join(" "));
    t.accept("word0x word1x word2x word3x", false);
    assert!(t.position.is_some());
    // The reused tables hold thousands of cells; Debug must not dump them.
    let shown = format!("{t:?}");
    assert!(shown.len() < 30_000, "Debug output is {} bytes", shown.len());
}

/// Changing slide before the first Start is not a pause: the take was never
/// started, so the session stays Ready (as seek and retake leave it).
#[test]
fn slide_navigation_before_start_stays_ready() {
    let mut s = Session::new(script(&["One two three", "Four five six", "Seven eight nine"]));
    s.next();
    assert_eq!((s.slide_index, s.phase), (1, Phase::Ready));
    s.previous();
    assert_eq!((s.slide_index, s.phase), (0, Phase::Ready));
    s.jump(2);
    assert_eq!((s.slide_index, s.phase), (2, Phase::Ready));
    s.restart();
    assert_eq!((s.slide_index, s.phase), (0, Phase::Ready));
    // A real pause is kept, and a running take keeps running.
    s.start();
    s.pause();
    s.next();
    assert_eq!((s.slide_index, s.phase), (1, Phase::Paused));
    s.start();
    s.next();
    assert_eq!((s.slide_index, s.phase), (2, Phase::Reading));
}

#[test]
fn navigation_before_start_still_gets_the_pre_roll() {
    let mut s = Session::new(two());
    s.configure(&Settings { pre_roll_secs: 3.0, ..Settings::default() });
    s.next();
    assert_eq!(s.phase, Phase::Ready);
    s.start();
    assert_eq!((s.phase, s.roll_ms), (Phase::Rolling, 3000));
}

const REFRAIN: &str =
    "Thank God for the grace. Thank God for the people. Thank God for this church.";

/// An edit elsewhere must not lose the place on a slide whose words repeat.
#[test]
fn revision_keeps_the_place_in_a_refrain() {
    let mut s = Session::new(script(&[REFRAIN, "This is the next slide"]));
    s.start();
    s.seek(8);
    s.pause();
    let mut change = script(&[REFRAIN, "This is the edited slide"]);
    change.revision = 2;
    assert!(s.apply_revision(change));
    assert_eq!((s.slide_index, s.tracker.position), (0, Some(7)));
    // Also within the first words, where the anchor is a single common word.
    s.seek(6);
    let mut change = script(&[REFRAIN, "This is the slide"]);
    change.revision = 3;
    assert!(s.apply_revision(change));
    assert_eq!(s.tracker.position, Some(5));
    s.seek(1);
    let mut change = script(&[REFRAIN, "The slide"]);
    change.revision = 4;
    assert!(s.apply_revision(change));
    assert_eq!(s.tracker.position, Some(0));
}

/// A slide of one repeated word, read to its end: a revision during the
/// paused countdown waits on the next slide, as for any other slide.
#[test]
fn revision_after_a_finished_refrain_slide_waits_on_the_next_slide() {
    let mut s = Session::new(script(&["amen amen amen amen", "This is the next slide"]));
    s.start();
    s.seek(4);
    s.pause();
    let mut change = script(&["amen amen amen amen", "This is the edited slide"]);
    change.revision = 2;
    assert!(s.apply_revision(change));
    assert_eq!((s.slide_index, s.tracker.position), (1, None));
}
