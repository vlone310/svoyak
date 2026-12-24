//! Чистая логика кнопки: без сети, часов и потоков.
//!
//! Время всюду передаётся снаружи как [`Duration`] от запуска сервера.
//!
//! # Почему порядок честный
//!
//! Телефон сверяет часы с сервером и присылает момент нажатия в серверном
//! времени. Сервер верит ему, но не дальше чем на `compensation` назад от
//! момента, когда сообщение пришло. Поэтому любое сообщение, пришедшее позже
//! чем `лучшее нажатие + compensation`, заведомо не может оказаться раньше
//! лучшего, и ровно в этот момент решение можно объявлять окончательным.

use std::{collections::BTreeMap, time::Duration};

use rand::{Rng, seq::IndexedRandom};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlayerId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuzzerConfig {
    /// За сколько до зажигания кнопок об этом узнают телефоны, чтобы кнопки
    /// загорелись у всех одновременно.
    pub open_lead: Duration,
    /// Наибольшая задержка сети, которую сервер компенсирует. На столько же
    /// может задержаться объявление первого нажавшего.
    pub compensation: Duration,
    /// На сколько блокируется кнопка за нажатие до сигнала.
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

/// Засчитанное нажатие.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Press {
    pub player: PlayerId,
    /// Время от зажигания кнопок до нажатия.
    #[serde(rename = "reaction_ms", serialize_with = "crate::protocol::as_millis")]
    pub reaction: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Кнопки ни на что не влияют.
    Idle,
    /// Вопрос читают: нажатие считается фальстартом.
    Reading {
        since: Duration,
    },
    /// Кнопки горят (или загорятся в `open_at`).
    Open {
        open_at: Duration,
        closes_at: Option<Duration>,
        /// С какого момента раннее нажатие наказывается. `None`, если кнопки
        /// открыли повторно, после неверного ответа.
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
    /// Кнопка ещё заблокирована за фальстарт.
    Locked,
    Ignored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Первый в `presses` нажал раньше всех и отвечает. Дальше по порядку те,
    /// чьи нажатия успели прийти до решения.
    Winner {
        player: PlayerId,
        presses: Vec<Press>,
    },
    Nobody,
}

#[derive(Debug, Clone, Default)]
pub struct PlayerButton {
    pub locked_until: Option<Duration>,
    /// Уже ответил неверно на этот вопрос.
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

    /// Новый вопрос: прошлые блокировки и исключения снимаются.
    pub fn start_reading(&mut self, now: Duration) {
        self.players
            .values_mut()
            .for_each(|p| *p = PlayerButton::default());
        self.phase = Phase::Reading { since: now };
    }

    /// Зажигает кнопки через `open_lead`; `window` ограничивает время на нажатие.
    /// Возвращает момент зажигания.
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

    /// Исключает отвечавшего до следующего вопроса и открывает кнопки остальным.
    /// `None`, если сейчас никто не отвечает.
    pub fn reject_answer(&mut self, now: Duration, window: Option<Duration>) -> Option<Duration> {
        let Phase::Answering { player } = self.phase else {
            return None;
        };
        if let Some(button) = self.players.get_mut(&player) {
            button.excluded = true;
        }
        Some(self.open(now, window))
    }

    pub fn close(&mut self) {
        self.phase = Phase::Idle;
    }

    /// `claimed` — момент нажатия по словам телефона, `arrived` — когда
    /// сообщение дошло до сервера.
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
            Phase::Idle | Phase::Answering { .. } => return PressOutcome::Ignored,
        };
        if false_start_from.is_some_and(|from| at >= from) {
            // Повторные нажатия до сигнала продлевают блокировку, иначе
            // выгодно было бы долбить по кнопке заранее.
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

    /// Когда нужно вызвать [`Buzzer::poll`], чтобы не опоздать с решением.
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
        // Ждать стоит, только если кто-то ещё мог нажать раньше лучшего.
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

    /// Принимает решение, если пора. При совпадении времени решает жребий.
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

    /// Вопрос читают с 1000 мс, кнопки загораются в 2000 мс.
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
        b.press(A, Some(ms(2000)), ms(2900)); // не раньше 2650
        b.press(B, Some(ms(2600)), ms(2901)); // не раньше 2651
        b.press(C, Some(ms(9000)), ms(2902)); // не позже 2902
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
        assert_eq!(b.press(B, Some(ms(3100)), ms(3100)), PressOutcome::Ignored);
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

    /// Шесть игроков, случайные нажатия и задержки в пределах компенсации:
    /// выигрывает всегда нажавший раньше, в каком бы порядке ни дошли сообщения.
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
                // Решение, срок которого наступил до прихода сообщения.
                if let Some(due) = b.deadline().filter(|d| *d < arrived) {
                    decided = b.poll(due, &mut rng);
                    break;
                }
                b.press(player, Some(at), arrived);
            }
            let decided = decided.or_else(|| b.poll(ms(2000), &mut rng));
            assert!(matches!(decided, Some(Decision::Winner { player, .. }) if player == expected));
        }
        // Проверка не пустая: без поправки на задержку ошибок было бы много.
        assert!(arrived_first_but_lost > 2000, "{arrived_first_but_lost}");
    }
}
