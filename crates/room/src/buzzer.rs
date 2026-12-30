//! Pure buzzer logic: no network, clocks or threads.
//!
//! Time always comes from the outside as a [`Duration`] since the server started.
//!
//! # Why the order is fair
//!
//! A phone syncs its clock with the server and sends the moment of the press in
//! server time. The server believes it, but no further back than `compensation`
//! before the message arrived. So a message that arrives later than
//! `best press + compensation` cannot possibly beat the best one, and this is
//! exactly when the decision becomes final.

use std::{collections::BTreeMap, time::Duration};

use rand::{Rng, seq::IndexedRandom};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlayerId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuzzerConfig {
    /// How early phones learn that the buzzers are about to light up, so that
    /// they light up for everyone at once.
    pub open_lead: Duration,
    /// The largest network delay the server compensates for. Announcing the winner
    /// may take just as long.
    pub compensation: Duration,
    /// How long a press before the signal locks the buzzer.
    pub false_start_lock: Duration,
}

impl Default for BuzzerConfig {
    fn default() -> Self {
        Self {
            open_lead: Duration::from_millis(200),
            compensation: Duration::from_millis(250),
            false_start_lock: Duration::from_secs(3),
        }
    }
}

/// A press that counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Press {
    pub player: PlayerId,
    /// Time from the buzzers lighting up to the press.
    #[serde(rename = "reaction_ms", serialize_with = "crate::protocol::as_millis")]
    pub reaction: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Presses do nothing.
    Idle,
    /// The question is being read: a press is a false start.
    Reading {
        since: Duration,
    },
    /// The buzzers are lit, or will be at `open_at`.
    Open {
        open_at: Duration,
        closes_at: Option<Duration>,
        /// From when an early press is punished. `None` if the buzzers were
        /// lit again after a wrong answer.
        false_start_from: Option<Duration>,
        presses: Vec<Press>,
    },
    Answering {
        player: PlayerId,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressOutcome {
    Accepted,
    FalseStart {
        locked_until: Duration,
    },
    /// Still locked after a false start.
    Locked,
    /// Someone else is already answering.
    Late,
    Ignored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The first of `presses` was the earliest and answers. Then, in order, those
    /// whose presses arrived before the decision.
    Winner {
        player: PlayerId,
        presses: Vec<Press>,
    },
    Nobody,
}

#[derive(Debug, Clone, Default)]
pub struct PlayerButton {
    pub locked_until: Option<Duration>,
    /// Must not press until the next question.
    pub excluded: bool,
}

#[derive(Debug)]
pub struct Buzzer {
    config: BuzzerConfig,
    phase: Phase,
    players: BTreeMap<PlayerId, PlayerButton>,
}

impl Buzzer {
    pub fn new(config: BuzzerConfig) -> Self {
        Self {
            config,
            phase: Phase::Idle,
            players: BTreeMap::new(),
        }
    }

    pub fn set_config(&mut self, config: BuzzerConfig) {
        self.config = config;
    }

    /// Ignore the player's presses until the next question.
    pub fn exclude(&mut self, player: PlayerId) {
        if let Some(button) = self.players.get_mut(&player) {
            button.excluded = true;
        }
    }

    pub fn give_turn(&mut self, player: PlayerId) {
        if self.players.contains_key(&player) {
            self.phase = Phase::Answering { player };
        }
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    pub fn button(&self, player: PlayerId) -> Option<&PlayerButton> {
        self.players.get(&player)
    }

    pub fn has_pressed(&self, player: PlayerId) -> bool {
        matches!(&self.phase, Phase::Open { presses, .. } if presses.iter().any(|p| p.player == player))
    }

    pub fn add_player(&mut self, player: PlayerId) {
        self.players.entry(player).or_default();
    }

    pub fn remove_player(&mut self, player: PlayerId) {
        self.players.remove(&player);
        match &mut self.phase {
            Phase::Open { presses, .. } => presses.retain(|p| p.player != player),
            Phase::Answering { player: answering } if *answering == player => {
                self.phase = Phase::Idle
            }
            _ => {}
        }
    }

    /// A new question: earlier locks and exclusions are lifted.
    pub fn start_reading(&mut self, now: Duration) {
        self.reset();
        self.phase = Phase::Reading { since: now };
    }

    /// A new question without reading time: earlier locks and exclusions are lifted,
    /// and the buzzers wait to be lit.
    pub fn reset(&mut self) {
        self.players
            .values_mut()
            .for_each(|p| *p = PlayerButton::default());
        self.phase = Phase::Idle;
    }

    /// Limits the time to press while the buzzers are already lit; presses that
    /// have been made still count.
    pub fn limit(&mut self, now: Duration, window: Duration) {
        if let Phase::Open {
            open_at, closes_at, ..
        } = &mut self.phase
        {
            *closes_at = Some(now.max(*open_at) + window);
        }
    }

    /// Lights the buzzers after `open_lead`; `window` limits the time to press.
    /// Returns the moment they light up.
    pub fn open(&mut self, now: Duration, window: Option<Duration>) -> Duration {
        let open_at = now + self.config.open_lead;
        let false_start_from = match self.phase {
            Phase::Reading { since } => Some(since),
            _ => None,
        };
        self.phase = Phase::Open {
            open_at,
            closes_at: window.map(|w| open_at + w),
            false_start_from,
            presses: Vec::new(),
        };
        open_at
    }

    /// Excludes whoever answered until the next question and lights the buzzers for
    /// the rest. `None` if nobody is answering.
    pub fn reject_answer(&mut self, now: Duration, window: Option<Duration>) -> Option<Duration> {
        let Phase::Answering { player } = self.phase else {
            return None;
        };
        self.exclude(player);
        Some(self.open(now, window))
    }

    pub fn close(&mut self) {
        self.phase = Phase::Idle;
    }

    /// `claimed` is the moment of the press according to the phone, `arrived` is when
    /// the message reached the server.
    pub fn press(
        &mut self,
        player: PlayerId,
        claimed: Option<Duration>,
        arrived: Duration,
    ) -> PressOutcome {
        let earliest = arrived.saturating_sub(self.config.compensation);
        let at = claimed.unwrap_or(arrived).clamp(earliest, arrived);

        let Some(button) = self.players.get_mut(&player) else {
            return PressOutcome::Ignored;
        };
        if button.excluded {
            return PressOutcome::Ignored;
        }

        let false_start_from = match &self.phase {
            Phase::Reading { since } => Some(*since),
            Phase::Open {
                open_at,
                false_start_from,
                ..
            } if at < *open_at => *false_start_from,
            Phase::Open { .. } => None,
            Phase::Answering { player: answering } if *answering != player => {
                let locked = button.locked_until.is_some_and(|until| at < until);
                return if locked {
                    PressOutcome::Locked
                } else {
                    PressOutcome::Late
                };
            }
            Phase::Idle | Phase::Answering { .. } => return PressOutcome::Ignored,
        };
        if false_start_from.is_some_and(|from| at >= from) {
            // Pressing again before the signal extends the lock, otherwise mashing
            // the button in advance would pay off.
            let locked_until = at + self.config.false_start_lock;
            button.locked_until = Some(locked_until);
            return PressOutcome::FalseStart { locked_until };
        }

        let Phase::Open {
            open_at,
            closes_at,
            presses,
            ..
        } = &mut self.phase
        else {
            return PressOutcome::Ignored;
        };
        if at < *open_at
            || closes_at.is_some_and(|c| at >= c)
            || presses.iter().any(|p| p.player == player)
        {
            return PressOutcome::Ignored;
        }
        if button.locked_until.is_some_and(|until| at < until) {
            return PressOutcome::Locked;
        }
        presses.push(Press {
            player,
            reaction: at - *open_at,
        });
        PressOutcome::Accepted
    }

    /// When [`Buzzer::poll`] must be called for the decision to be on time.
    pub fn deadline(&self) -> Option<Duration> {
        let Phase::Open {
            open_at,
            closes_at,
            presses,
            ..
        } = &self.phase
        else {
            return None;
        };
        let Some(best) = presses.iter().map(|p| *open_at + p.reaction).min() else {
            let all_excluded =
                !self.players.is_empty() && self.players.values().all(|p| p.excluded);
            return if all_excluded {
                Some(Duration::ZERO)
            } else {
                closes_at.map(|c| c + self.config.compensation)
            };
        };
        // Waiting only makes sense if someone else could still have been earlier.
        let someone_may_be_earlier = self.players.iter().any(|(id, p)| {
            !p.excluded
                && !presses.iter().any(|x| x.player == *id)
                && p.locked_until.is_none_or(|until| until <= best)
        });
        Some(if someone_may_be_earlier {
            best + self.config.compensation
        } else {
            Duration::ZERO
        })
    }

    /// Decides if it is time to. An exact tie is settled by a draw.
    pub fn poll(&mut self, now: Duration, rng: &mut impl Rng) -> Option<Decision> {
        if self.deadline()? > now {
            return None;
        }
        let Phase::Open { presses, .. } = &mut self.phase else {
            return None;
        };
        let mut presses = std::mem::take(presses);
        presses.sort_by_key(|p| p.reaction);
        let Some(first) = presses.first().copied() else {
            self.phase = Phase::Idle;
            return Some(Decision::Nobody);
        };
        let tied: Vec<usize> = (0..presses.len())
            .filter(|&i| presses[i].reaction == first.reaction)
            .collect();
        presses.swap(0, *tied.choose(rng).unwrap_or(&0));
        let player = presses[0].player;
        self.phase = Phase::Answering { player };
        Some(Decision::Winner { player, presses })
    }
}

#[cfg(test)]
mod tests {
    use rand::{RngExt, SeedableRng, rngs::StdRng};

    use super::*;

    const A: PlayerId = PlayerId(1);
    const B: PlayerId = PlayerId(2);
    const C: PlayerId = PlayerId(3);

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn rng() -> StdRng {
        StdRng::seed_from_u64(7)
    }

    fn buzzer() -> Buzzer {
        let mut b = Buzzer::new(BuzzerConfig::default());
        [A, B, C].into_iter().for_each(|p| b.add_player(p));
        b
    }

    /// Reading starts at 1000 ms, the buzzers light up at 2000 ms.
    fn opened(window: Option<Duration>) -> Buzzer {
        let mut b = buzzer();
        b.start_reading(ms(1000));
        assert_eq!(b.open(ms(1800), window), ms(2000));
        b
    }

    fn winner(b: &mut Buzzer, now: Duration) -> Option<PlayerId> {
        match b.poll(now, &mut rng()) {
            Some(Decision::Winner { player, .. }) => Some(player),
            _ => None,
        }
    }

    #[test]
    fn earlier_press_wins_even_if_it_arrives_later() {
        let mut b = opened(None);
        assert_eq!(b.press(B, Some(ms(2340)), ms(2342)), PressOutcome::Accepted);
        assert_eq!(b.press(A, Some(ms(2300)), ms(2480)), PressOutcome::Accepted);
        assert_eq!(winner(&mut b, ms(2549)), None);
        assert_eq!(winner(&mut b, ms(2550)), Some(A));
    }

    #[test]
    fn decides_at_once_when_nobody_can_be_earlier() {
        let mut b = opened(None);
        b.press(C, Some(ms(1900)), ms(1901));
        b.press(A, Some(ms(2300)), ms(2301));
        assert_eq!(winner(&mut b, ms(2302)), None);
        b.press(B, Some(ms(2310)), ms(2311));
        assert_eq!(winner(&mut b, ms(2311)), Some(A));
    }

    #[test]
    fn claimed_time_is_clamped() {
        let mut b = opened(None);
        b.press(A, Some(ms(2000)), ms(2900)); // no earlier than 2650
        b.press(B, Some(ms(2600)), ms(2901)); // no earlier than 2651
        b.press(C, Some(ms(9000)), ms(2902)); // no later than 2902
        let Some(Decision::Winner { presses, .. }) = b.poll(ms(2902), &mut rng()) else {
            panic!()
        };
        assert_eq!(
            presses.iter().map(|p| p.reaction).collect::<Vec<_>>(),
            [ms(650), ms(651), ms(902)]
        );
    }

    #[test]
    fn false_start_locks_and_repeats_extend_it() {
        let mut b = opened(None);
        assert_eq!(
            b.press(A, Some(ms(1500)), ms(1801)),
            PressOutcome::FalseStart {
                locked_until: ms(4551)
            }
        );
        assert_eq!(
            b.press(A, Some(ms(1999)), ms(2010)),
            PressOutcome::FalseStart {
                locked_until: ms(4999)
            }
        );
        assert_eq!(b.press(A, Some(ms(4998)), ms(4998)), PressOutcome::Locked);
        assert_eq!(b.press(A, Some(ms(4999)), ms(4999)), PressOutcome::Accepted);
    }

    #[test]
    fn press_before_question_is_not_a_false_start() {
        let mut b = buzzer();
        b.start_reading(ms(1000));
        assert_eq!(b.press(A, Some(ms(990)), ms(1010)), PressOutcome::Ignored);
        assert_eq!(
            b.press(A, Some(ms(1000)), ms(1011)),
            PressOutcome::FalseStart {
                locked_until: ms(4000)
            }
        );
        b.start_reading(ms(1100));
        assert!(b.button(A).unwrap().locked_until.is_none());
    }

    #[test]
    fn wrong_answer_reopens_for_others_without_penalty() {
        let mut b = opened(None);
        b.press(A, Some(ms(2100)), ms(2101));
        assert_eq!(winner(&mut b, ms(3000)), Some(A));
        assert_eq!(b.press(B, Some(ms(3100)), ms(3100)), PressOutcome::Late);
        assert_eq!(b.reject_answer(ms(4000), None), Some(ms(4200)));
        assert_eq!(b.press(B, Some(ms(4100)), ms(4101)), PressOutcome::Ignored);
        assert_eq!(b.press(A, Some(ms(4210)), ms(4211)), PressOutcome::Ignored);
        assert_eq!(b.press(B, Some(ms(4220)), ms(4221)), PressOutcome::Accepted);
        assert_eq!(b.press(C, Some(ms(4230)), ms(4231)), PressOutcome::Accepted);
        assert_eq!(winner(&mut b, ms(4231)), Some(B));
    }

    #[test]
    fn window_counts_presses_delayed_by_network() {
        let mut b = opened(Some(ms(5000)));
        assert_eq!(b.press(B, Some(ms(7000)), ms(7001)), PressOutcome::Ignored);
        assert_eq!(b.poll(ms(7249), &mut rng()), None);
        assert_eq!(b.press(A, Some(ms(6999)), ms(7240)), PressOutcome::Accepted);
        assert_eq!(winner(&mut b, ms(7249)), Some(A));

        let mut b = opened(Some(ms(5000)));
        assert_eq!(b.poll(ms(7250), &mut rng()), Some(Decision::Nobody));
        assert_eq!(b.phase(), &Phase::Idle);
    }

    #[test]
    fn limit_can_be_set_while_lit() {
        let mut b = opened(None);
        assert_eq!(b.deadline(), None);
        b.limit(ms(9000), ms(5000));
        assert_eq!(
            b.press(A, Some(ms(13_999)), ms(14_100)),
            PressOutcome::Accepted
        );
        assert_eq!(
            b.press(B, Some(ms(14_001)), ms(14_101)),
            PressOutcome::Ignored
        );
        assert_eq!(winner(&mut b, ms(14_249)), Some(A));
    }

    #[test]
    fn reset_lifts_exclusions_and_early_presses_are_free() {
        let mut b = opened(None);
        b.exclude(A);
        b.reset();
        b.open(ms(5000), None);
        assert_eq!(b.press(A, Some(ms(5100)), ms(5101)), PressOutcome::Ignored);
        assert_eq!(b.press(A, Some(ms(5200)), ms(5201)), PressOutcome::Accepted);
    }

    #[test]
    fn nobody_left_to_answer() {
        let mut b = Buzzer::new(BuzzerConfig::default());
        b.add_player(A);
        b.open(ms(0), None);
        b.press(A, None, ms(300));
        assert_eq!(winner(&mut b, ms(300)), Some(A));
        b.reject_answer(ms(400), None);
        assert_eq!(b.poll(ms(400), &mut rng()), Some(Decision::Nobody));
    }

    #[test]
    fn exact_tie_is_a_fair_draw() {
        let mut rng = rng();
        let mut wins = BTreeMap::<PlayerId, u32>::new();
        for _ in 0..3000 {
            let mut b = opened(None);
            [A, B, C].into_iter().for_each(|p| {
                b.press(p, Some(ms(2300)), ms(2310));
            });
            let Some(Decision::Winner { player, .. }) = b.poll(ms(2310), &mut rng) else {
                panic!()
            };
            *wins.entry(player).or_default() += 1;
        }
        assert!(
            wins.len() == 3 && wins.values().all(|w| (900..1100).contains(w)),
            "{wins:?}"
        );
    }

    /// Six players, random presses and delays within the compensation: the earliest
    /// press always wins, whatever order the messages arrive in.
    #[test]
    fn random_network_never_changes_the_winner() {
        let mut rng = StdRng::seed_from_u64(42);
        let mut arrived_first_but_lost = 0;
        for _ in 0..20_000 {
            let mut b = Buzzer::new(BuzzerConfig::default());
            let mut presses: Vec<_> = (0..6)
                .map(|i| {
                    b.add_player(PlayerId(i));
                    let at = Duration::from_micros(rng.random_range(200_000..700_000));
                    (
                        at + Duration::from_micros(rng.random_range(1_000..250_000)),
                        at,
                        PlayerId(i),
                    )
                })
                .collect();
            b.open(ms(0), None);
            let expected = presses.iter().min_by_key(|p| p.1).unwrap().2;
            presses.sort();
            arrived_first_but_lost += u32::from(presses[0].2 != expected);

            let mut decided = None;
            for (arrived, at, player) in presses {
                // A decision that was due before this message arrived.
                if let Some(due) = b.deadline().filter(|d| *d < arrived) {
                    decided = b.poll(due, &mut rng);
                    break;
                }
                b.press(player, Some(at), arrived);
            }
            let decided = decided.or_else(|| b.poll(ms(2000), &mut rng));
            assert!(matches!(decided, Some(Decision::Winner { player, .. }) if player == expected));
        }
        // The test is not vacuous: without compensation there would be many mistakes.
        assert!(arrived_first_but_lost > 2000, "{arrived_first_but_lost}");
    }
}
