use gentle_core::{command_center::SessionState as Phase, dot_follow::Book};

const A: [u8; 32] = [1; 32];
const B: [u8; 32] = [2; 32];

#[test]
fn following_is_a_baseline_not_a_completion_or_prompt() {
    let mut book = Book::default();
    assert!(book.follow(A, Phase::Idle));
    assert!(!book.follow(A, Phase::Working));
    assert!(!book.observe(B, Phase::Working));
    assert!(!book.observe(A, Phase::Idle));
    assert_eq!(book.totals(), [0, 0, 0]);
    assert!(book.observe(A, Phase::Working));
    assert!(!book.observe(A, Phase::Working));
    assert!(book.observe(A, Phase::Idle));
    assert_eq!(book.totals(), [0, 0, 0]);
    assert!(book.observe(A, Phase::SubagentsWork));
    assert!(!book.observe(A, Phase::Unopened));
    assert!(!book.observe(A, Phase::Asleep));
    assert!(book.observe(A, Phase::DoneUnseen));
    assert!(!book.observe(A, Phase::DoneUnseen));
    assert_eq!(book.totals(), [1, 0, 0]);
}

#[test]
fn restart_preserves_attention_without_replaying_or_inventing_a_result() {
    let mut book = Book::default();
    assert!(book.follow(A, Phase::Working));
    assert!(book.observe(A, Phase::NeedsYou));
    let saved = serde_json::to_string(&book).unwrap();
    let mut restored: Book = serde_json::from_str(&saved).unwrap();
    assert!(!restored.observe(A, Phase::NeedsYou));
    assert!(restored.observe(A, Phase::Failed));
    assert!(restored.observe(A, Phase::Idle));
    assert_eq!(restored.totals(), [0, 1, 1]);
    assert!(restored.unfollow(A));
    assert!(!restored.observe(A, Phase::Working));
    assert!(!restored.contains(A));
    assert_eq!(restored.totals(), [0, 1, 1]);
}
