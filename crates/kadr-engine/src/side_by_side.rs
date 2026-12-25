//! Asking the same question about several things at once: what most of the
//! answer waits for is the disk, not the processor (decision record 0076).

use std::panic::resume_unwind;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// The answers of `answer` about each of `questions`, in the questions' order,
/// with at most `most_at_once` of them worked out at the same time.
///
/// The calling thread works too, and every other thread has ended when this
/// returns: `answer` may borrow what it needs. A panic of `answer` goes on in the
/// calling thread, as if it had asked the questions one by one. A thread the
/// system refuses to start only means fewer answers at once.
pub fn answers_side_by_side<Question: Sync, Answer: Send>(
    questions: &[Question],
    most_at_once: usize,
    answer: impl Fn(&Question) -> Answer + Sync,
) -> Vec<Answer> {
    let next_question = AtomicUsize::new(0);
    let answer_the_next_ones = || {
        let mut answers = Vec::new();
        loop {
            let index = next_question.fetch_add(1, Ordering::Relaxed);
            let Some(question) = questions.get(index) else {
                return answers;
            };
            answers.push((index, answer(question)));
        }
    };
    let helper_count = most_at_once.min(questions.len()).saturating_sub(1);
    let mut answers = thread::scope(|scope| {
        let helpers: Vec<_> = (0..helper_count)
            .filter_map(|_| {
                thread::Builder::new()
                    .name("kadr-side-by-side".to_string())
                    .spawn_scoped(scope, answer_the_next_ones)
                    .ok()
            })
            .collect();
        let mut answers = answer_the_next_ones();
        for helper in helpers {
            match helper.join() {
                Ok(more_answers) => answers.extend(more_answers),
                Err(panic) => resume_unwind(panic),
            }
        }
        answers
    });
    answers.sort_unstable_by_key(|(index, _)| *index);
    answers.into_iter().map(|(_, answer)| answer).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Barrier;
    use std::time::Duration;

    #[test]
    fn the_answers_come_in_the_order_of_the_questions() {
        let questions: Vec<u64> = (0..50).collect();
        for most_at_once in [0, 1, 3, 8, 200] {
            let answers = answers_side_by_side(&questions, most_at_once, |question| {
                // The first ones are the slowest.
                thread::sleep(Duration::from_micros(400 - question * 8));
                question * 2
            });
            let expected: Vec<u64> = questions.iter().map(|question| question * 2).collect();
            assert_eq!(answers, expected, "{most_at_once} at once");
        }
        assert!(answers_side_by_side(&[], 4, |question: &u64| *question).is_empty());
    }

    #[test]
    fn several_questions_are_answered_at_the_same_time() {
        // Each answer waits for the three others: one after the other, the
        // first would wait for ever.
        let all_here = Barrier::new(4);
        let answers = answers_side_by_side(&[1, 2, 3, 4], 4, |question| {
            all_here.wait();
            *question
        });
        assert_eq!(answers, [1, 2, 3, 4]);
    }

    #[test]
    fn a_panic_reaches_the_caller_once_the_others_are_done() {
        let answered = AtomicUsize::new(0);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            answers_side_by_side(&[0, 1, 2, 3, 4, 5], 3, |question| {
                assert_ne!(*question, 2, "this file breaks the reader");
                answered.fetch_add(1, Ordering::Relaxed);
            })
        }));
        assert!(outcome.is_err());
        assert_eq!(answered.load(Ordering::Relaxed), 5);
    }
}
