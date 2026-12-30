use std::time::Duration;

use crate::judge::{HostJudge, Judge, Ruling};
use crate::state::*;
use crate::{
    Bid, CommandError, Event, HostCommand, Pack, PlayerCommand, Question, QuestionType,
    RoundStarter, Rules, Theme,
};

type Done = Result<(), CommandError>;

/// A game. Knows nothing about clocks or networking: time is passed to [`Game::advance`].
pub struct Game {
    pack: Pack,
    judge: Box<dyn Judge>,
    state: GameState,
    /// Themes of the current round, answers included.
    themes: Vec<Theme>,
    current: Option<Current>,
    auction_order: Vec<PlayerId>,
    /// Finalists from the lowest score to the highest.
    finalists: Vec<PlayerId>,
    sheets: Vec<FinalSheet>,
    /// How many finalists have been judged.
    judged: usize,
    tiebreaks_played: usize,
    events: Vec<Event>,
}

/// The question being played.
struct Current {
    question: Question,
    view: QuestionView,
    stake: i64,
    /// The only player allowed to answer: set for the cat in the bag and the auction.
    answerer: Option<PlayerId>,
    attempts: Vec<Attempt>,
    /// The clip has ended, failed or was stopped. True if there is none.
    media_done: bool,
    /// Reading time not yet spent or given to a timer, in milliseconds.
    reading_ms: u64,
    /// What was left of the time to press when somebody pressed.
    buzz_ms_left: u64,
}

impl Game {
    /// Starts a game judged by the host. Rules come from `pack.rules`
    /// and may be changed before the call.
    pub fn new(pack: Pack, players: Vec<(PlayerId, String)>) -> Result<Self, CommandError> {
        Self::with_judge(pack, players, Box::new(HostJudge))
    }

    pub fn with_judge(
        pack: Pack,
        players: Vec<(PlayerId, String)>,
        judge: Box<dyn Judge>,
    ) -> Result<Self, CommandError> {
        let unique = players
            .iter()
            .enumerate()
            .all(|(i, (id, _))| players[..i].iter().all(|(other, _)| other != id));
        if players.is_empty() || !unique {
            return Err(CommandError::BadPlayers);
        }
        if !pack.problems().is_empty() {
            return Err(CommandError::BadPack);
        }
        let state = GameState {
            title: pack.title.clone(),
            chooser: players[0].0,
            players: players
                .into_iter()
                .map(|(id, name)| PlayerState {
                    id,
                    name,
                    score: 0,
                    active: true,
                    locked_ms: 0,
                })
                .collect(),
            round: RoundInfo {
                index: 0,
                name: String::new(),
                kind: RoundKind::Normal,
            },
            board: Vec::new(),
            phase: Phase::RoundIntro,
            timer: None,
            round_timer: None,
            paused: false,
            media_playing: false,
        };
        let mut game = Self {
            pack,
            judge,
            state,
            themes: Vec::new(),
            current: None,
            auction_order: Vec::new(),
            finalists: Vec::new(),
            sheets: Vec::new(),
            judged: 0,
            tiebreaks_played: 0,
            events: Vec::new(),
        };
        game.start_round(0);
        game.events.clear();
        Ok(game)
    }

    /// State that is safe to show to everyone.
    pub fn state(&self) -> &GameState {
        &self.state
    }

    /// State for the host, with the right answer and secret bets.
    pub fn host_state(&self) -> HostState {
        HostState {
            game: self.state.clone(),
            answer: self.current.as_ref().map(|c| AnswerKey {
                text: c.question.text.clone(),
                answer: c.question.answer.clone(),
                accept: c.question.accept.clone(),
                comment: c.question.comment.clone(),
                host_note: c.question.host_note.clone(),
            }),
            final_sheets: self.sheets.clone(),
            actions: self.host_actions(),
        }
    }

    fn host_actions(&self) -> Vec<HostCommand> {
        if matches!(self.state.phase, Phase::GameOver { .. }) {
            return Vec::new();
        }
        if self.state.paused {
            return vec![HostCommand::Resume];
        }
        let mut actions = match &self.state.phase {
            Phase::RoundIntro | Phase::Reading { .. } | Phase::Buzzing { .. } => {
                vec![HostCommand::Continue]
            }
            Phase::Answering { .. } | Phase::FinalJudging { .. } => vec![
                HostCommand::Judge { correct: true },
                HostCommand::Judge { correct: false },
            ],
            Phase::Reveal { attempts, .. } => {
                let fixes = attempts.iter().enumerate();
                std::iter::once(HostCommand::Continue)
                    .chain(fixes.map(|(attempt, a)| HostCommand::Rejudge {
                        attempt,
                        correct: !a.correct,
                    }))
                    .collect()
            }
            _ => Vec::new(),
        };
        if self.state.media_playing && !actions.contains(&HostCommand::Continue) {
            actions.push(HostCommand::Continue);
        }
        if self.current.is_some() {
            actions.push(HostCommand::CancelQuestion);
        }
        if self.state.round.kind != RoundKind::Final {
            actions.push(HostCommand::EndRound);
        }
        actions.push(HostCommand::Pause);
        actions
    }

    pub fn rules(&self) -> &Rules {
        &self.pack.rules
    }

    /// Player command. On error the state does not change.
    pub fn player(
        &mut self,
        player: PlayerId,
        command: PlayerCommand,
    ) -> Result<Vec<Event>, CommandError> {
        if !self.state.players.iter().any(|p| p.id == player) {
            return Err(CommandError::UnknownPlayer);
        }
        if self.state.paused {
            return Err(CommandError::Paused);
        }
        match command {
            PlayerCommand::Choose { theme, question } => self.choose(player, theme, question),
            PlayerCommand::Buzz => self.buzz(player),
            PlayerCommand::GiveCat { to } => self.give_cat(player, to),
            PlayerCommand::SetCatPrice { price } => self.set_cat_price(player, price),
            PlayerCommand::Bid { bid } => self.bid(player, bid),
            PlayerCommand::Answer { text } => self.answer(player, text),
            PlayerCommand::RemoveFinalTheme { theme } => self.remove_final_theme(player, theme),
            PlayerCommand::FinalBet { amount } => self.final_bet(player, amount),
        }?;
        Ok(std::mem::take(&mut self.events))
    }

    /// Host command. On error the state does not change.
    pub fn host(&mut self, command: HostCommand) -> Result<Vec<Event>, CommandError> {
        let needs_running = matches!(
            command,
            HostCommand::Continue
                | HostCommand::Judge { .. }
                | HostCommand::CancelQuestion
                | HostCommand::EndRound
        );
        if self.state.paused && needs_running {
            return Err(CommandError::Paused);
        }
        match command {
            HostCommand::Continue if self.state.media_playing => {
                self.start_question_timer();
                Ok(())
            }
            HostCommand::Continue => match self.state.phase {
                Phase::RoundIntro
                | Phase::Reading { .. }
                | Phase::Buzzing { .. }
                | Phase::Reveal { .. } => {
                    self.expire();
                    Ok(())
                }
                _ => Err(CommandError::WrongPhase),
            },
            HostCommand::Judge { correct } => self.judge_by_host(correct),
            HostCommand::Rejudge { attempt, correct } => self.rejudge(attempt, correct),
            HostCommand::CancelQuestion => self.cancel_question(),
            HostCommand::SetChooser { player } => self.set_chooser(player),
            HostCommand::SetScore { player, score } => self.set_score(player, score),
            HostCommand::EndRound => self.end_round(),
            HostCommand::Pause => {
                self.state.paused = true;
                Ok(())
            }
            HostCommand::Resume => {
                self.state.paused = false;
                Ok(())
            }
        }?;
        Ok(std::mem::take(&mut self.events))
    }

    /// The screen has played the question's clip or failed to: the timer starts.
    /// Ignored if no clip is awaited.
    pub fn media_finished(&mut self) -> Vec<Event> {
        if self.state.media_playing && !self.state.paused {
            self.start_question_timer();
        }
        std::mem::take(&mut self.events)
    }

    /// Tells the game how much time has passed since the last call.
    pub fn advance(&mut self, elapsed: Duration) -> Vec<Event> {
        let mut left = elapsed.as_millis() as u64;
        while left > 0 && !self.state.paused && !matches!(self.state.phase, Phase::GameOver { .. })
        {
            // Go to the nearest timeout, so that one long call
            // gives the same result as many short ones.
            let running = |timer: &Option<Timer>| {
                timer
                    .map(|t| t.remaining_ms)
                    .filter(|remaining| *remaining > 0)
            };
            let phase_end = running(&self.state.timer);
            let round_end = running(&self.state.round_timer);
            let step = [phase_end, round_end]
                .into_iter()
                .flatten()
                .fold(left, u64::min);
            left -= step;
            let timers = [&mut self.state.timer, &mut self.state.round_timer];
            for timer in timers.into_iter().flatten() {
                timer.remaining_ms = timer.remaining_ms.saturating_sub(step);
            }
            if let Some(current) = self.current.as_mut().filter(|_| self.state.media_playing) {
                current.reading_ms = current.reading_ms.saturating_sub(step);
            }
            for player in &mut self.state.players {
                player.locked_ms = player.locked_ms.saturating_sub(step);
            }
            if round_end == Some(step) {
                self.events.push(Event::RoundTimeUp);
                if matches!(self.state.phase, Phase::Choosing { .. }) {
                    self.next_round();
                    continue;
                }
            }
            if phase_end == Some(step) {
                self.expire();
            }
        }
        std::mem::take(&mut self.events)
    }

    /// What happens when the phase timer runs out. A player who made no move
    /// gets the most modest one.
    fn expire(&mut self) {
        match &self.state.phase {
            Phase::RoundIntro => self.begin_round(),
            Phase::Choosing { .. } => {
                let cheapest = self
                    .state
                    .board
                    .iter()
                    .enumerate()
                    .flat_map(|(t, theme)| {
                        let cells = theme.cells.iter().enumerate();
                        cells.map(move |(q, cell)| (t, q, cell))
                    })
                    .filter(|(_, _, cell)| !cell.played)
                    .min_by_key(|(_, _, cell)| cell.price)
                    .map(|(t, q, _)| (t, q));
                if let Some((theme, question)) = cheapest {
                    self.open_question(theme, question);
                }
            }
            Phase::CatRecipient {
                from, candidates, ..
            } => {
                let from = *from;
                if let Some(to) = candidates.iter().copied().min_by_key(|p| self.score(*p)) {
                    self.cat_given(from, to);
                }
            }
            Phase::CatPrice {
                player, options, ..
            } => {
                let (player, price) = (*player, options[0]);
                self.play_alone(player, price);
            }
            Phase::Auction(auction) => {
                let bid = match auction.min_bid {
                    Some(nominal) if auction.leader.is_none() => Bid::Amount(nominal),
                    _ => Bid::Pass,
                };
                self.apply_bid(auction.clone(), bid);
            }
            Phase::Reading { .. } => self.open_buttons(),
            Phase::Buzzing { .. } => self.reveal(),
            Phase::Answering { player, .. } => {
                let player = *player;
                self.events.push(Event::TimeUp { player });
            }
            Phase::Reveal { .. } => self.after_question(),
            Phase::FinalThemes { themes, .. } => {
                if let Some(theme) = themes.iter().position(|t| !t.removed) {
                    self.final_theme_removed(theme);
                }
            }
            Phase::FinalBets { .. } => {
                for sheet in &mut self.sheets {
                    sheet.bet.get_or_insert(1);
                }
                self.show_final_question();
            }
            Phase::FinalAnswers { .. } => self.judge_next_finalist(),
            Phase::FinalJudging { .. } | Phase::GameOver { .. } => {}
        }
    }

    // ---- Rounds ----

    fn start_round(&mut self, index: usize) {
        let round = &self.pack.rounds[index];
        let prices: Vec<Vec<i64>> = round
            .themes
            .iter()
            .enumerate()
            .map(|(t, theme)| {
                (0..theme.questions.len())
                    .map(|q| round.price(index, t, q))
                    .collect()
            })
            .collect();
        let (name, themes) = (round.name.clone(), round.themes.clone());
        if index > 0 && self.pack.rules.round_starter == RoundStarter::LowestScore {
            self.state.chooser = self.by_score()[0];
        }
        self.open_round(index, name, RoundKind::Normal, themes, prices);
    }

    fn start_tiebreak(&mut self, contenders: &[PlayerId]) {
        let theme = self.pack.tiebreak[self.tiebreaks_played].clone();
        self.tiebreaks_played += 1;
        for player in &mut self.state.players {
            player.active = contenders.contains(&player.id);
        }
        self.state.chooser = contenders[0];
        let prices = (0..theme.questions.len())
            .map(|q| theme.questions[q].price.unwrap_or(100 * (q as i64 + 1)))
            .collect();
        self.open_round(
            self.state.round.index + 1,
            "Перестрелка".to_owned(),
            RoundKind::Tiebreak,
            vec![theme],
            vec![prices],
        );
    }

    fn start_final(&mut self, themes: Vec<Theme>) {
        for player in &mut self.state.players {
            player.active = player.score > 0;
        }
        self.finalists = self.by_score();
        self.open_round(
            self.state.round.index + 1,
            "Финал".to_owned(),
            RoundKind::Final,
            themes,
            Vec::new(),
        );
    }

    fn open_round(
        &mut self,
        index: usize,
        name: String,
        kind: RoundKind,
        themes: Vec<Theme>,
        prices: Vec<Vec<i64>>,
    ) {
        self.state.round = RoundInfo { index, name, kind };
        self.state.round_timer = None;
        self.state.board = themes
            .iter()
            .zip(prices)
            .map(|(theme, prices)| BoardTheme {
                name: theme.name.clone(),
                comment: theme.comment.clone(),
                cells: prices
                    .into_iter()
                    .map(|price| Cell {
                        price,
                        played: false,
                    })
                    .collect(),
            })
            .collect();
        self.themes = themes;
        self.events.push(Event::RoundStarted { index });
        self.enter(Phase::RoundIntro, self.pack.rules.timers.intro);
    }

    /// The round intro is over.
    fn begin_round(&mut self) {
        if self.state.round.kind != RoundKind::Final {
            self.state.round_timer = self.pack.rules.timers.round.map(timer);
            self.enter_choosing();
        } else if self.themes.len() == 1 {
            self.start_final_bets(0);
        } else {
            let themes = self
                .themes
                .iter()
                .map(|theme| FinalTheme {
                    name: theme.name.clone(),
                    removed: false,
                })
                .collect();
            let player = self.finalists[0];
            self.enter(
                Phase::FinalThemes { player, themes },
                self.pack.rules.timers.final_theme,
            );
        }
    }

    fn next_round(&mut self) {
        let next = self.state.round.index + 1;
        if self.state.round.kind == RoundKind::Tiebreak {
            self.finish();
        } else if next < self.pack.rounds.len() {
            self.start_round(next);
        } else {
            match self.pack.final_round.clone() {
                Some(last) if self.state.players.iter().any(|p| p.score > 0) => {
                    self.start_final(last.themes);
                }
                _ => self.finish(),
            }
        }
    }

    /// Picks the winner among those who reached the last round.
    fn finish(&mut self) {
        let contenders = self.by_score();
        let best = contenders.iter().map(|p| self.score(*p)).max();
        let winners: Vec<PlayerId> = contenders
            .into_iter()
            .filter(|p| Some(self.score(*p)) == best)
            .collect();
        if winners.len() > 1 && self.tiebreaks_played < self.pack.tiebreak.len() {
            self.start_tiebreak(&winners);
        } else {
            self.events.push(Event::GameOver {
                winners: winners.clone(),
            });
            self.state.round_timer = None;
            self.enter(Phase::GameOver { winners }, None);
        }
    }

    fn end_round(&mut self) -> Done {
        if self.state.round.kind == RoundKind::Final
            || matches!(self.state.phase, Phase::GameOver { .. })
        {
            return Err(CommandError::WrongPhase);
        }
        // A revealed question is already played, an unfinished one is undone.
        if !matches!(self.state.phase, Phase::Reveal { .. }) {
            self.refund();
        }
        self.current = None;
        self.next_round();
        Ok(())
    }

    // ---- Picking a question ----

    fn enter_choosing(&mut self) {
        let player = self.state.chooser;
        self.enter(Phase::Choosing { player }, self.pack.rules.timers.choose);
    }

    fn choose(&mut self, player: PlayerId, theme: usize, question: usize) -> Done {
        let Phase::Choosing { player: chooser } = self.state.phase else {
            return Err(CommandError::WrongPhase);
        };
        its_turn(player, chooser)?;
        let cell = self
            .state
            .board
            .get(theme)
            .and_then(|t| t.cells.get(question));
        if cell.is_none_or(|cell| cell.played) {
            return Err(CommandError::Unavailable);
        }
        self.open_question(theme, question);
        Ok(())
    }

    fn open_question(&mut self, theme: usize, index: usize) {
        let cell = &mut self.state.board[theme].cells[index];
        cell.played = true;
        let price = cell.price;
        let question = self.themes[theme].questions[index].clone();
        let kind = question.kind;
        let theme_name = question
            .cat_theme
            .clone()
            .unwrap_or_else(|| self.themes[theme].name.clone());
        self.set_current(question, theme_name.clone(), Some(price));
        self.events.push(Event::QuestionChosen {
            theme,
            question: index,
            kind,
        });
        let chooser = self.state.chooser;
        match kind {
            QuestionType::Normal => self.show_question(),
            QuestionType::Cat => {
                let candidates: Vec<PlayerId> = self
                    .active()
                    .filter(|p| self.pack.rules.cat_to_self || *p != chooser)
                    .collect();
                if candidates.is_empty() {
                    self.cat_given(chooser, chooser);
                } else {
                    self.enter(
                        Phase::CatRecipient {
                            from: chooser,
                            theme: theme_name,
                            candidates,
                        },
                        self.pack.rules.timers.cat,
                    );
                }
            }
            QuestionType::Auction => self.start_auction(chooser, theme_name, price),
        }
    }

    fn set_current(&mut self, question: Question, theme: String, price: Option<i64>) {
        let reading = self.pack.rules.timers.reading;
        self.current = Some(Current {
            media_done: !question.media.has_clip(),
            reading_ms: millis(reading.unwrap_or_else(|| question.reading_time())),
            buzz_ms_left: 0,
            view: QuestionView {
                theme,
                price,
                kind: question.kind,
                text: question.text.clone(),
                media: question.media.clone(),
            },
            question,
            stake: price.unwrap_or(0),
            answerer: None,
            attempts: Vec::new(),
        });
    }

    // ---- Cat in the bag ----

    fn give_cat(&mut self, player: PlayerId, to: PlayerId) -> Done {
        let Phase::CatRecipient {
            from, candidates, ..
        } = &self.state.phase
        else {
            return Err(CommandError::WrongPhase);
        };
        its_turn(player, *from)?;
        if !candidates.contains(&to) {
            return Err(CommandError::BadRecipient);
        }
        self.cat_given(player, to);
        Ok(())
    }

    fn cat_given(&mut self, from: PlayerId, to: PlayerId) {
        self.events.push(Event::CatGiven { from, to });
        let (fixed, theme) = {
            let current = self.current();
            (current.question.cat_price, current.view.theme.clone())
        };
        let prices = || self.state.board.iter().flat_map(|t| &t.cells);
        let mut options = match fixed {
            Some(price) => vec![price],
            None => prices()
                .map(|c| c.price)
                .min()
                .into_iter()
                .chain(prices().map(|c| c.price).max())
                .collect(),
        };
        options.dedup();
        if let [price] = options[..] {
            self.play_alone(to, price);
        } else {
            self.enter(
                Phase::CatPrice {
                    player: to,
                    theme,
                    options,
                },
                self.pack.rules.timers.cat,
            );
        }
    }

    fn set_cat_price(&mut self, player: PlayerId, price: i64) -> Done {
        let Phase::CatPrice {
            player: owner,
            options,
            ..
        } = &self.state.phase
        else {
            return Err(CommandError::WrongPhase);
        };
        its_turn(player, *owner)?;
        if !options.contains(&price) {
            return Err(CommandError::BadBid);
        }
        self.play_alone(player, price);
        Ok(())
    }

    /// One player plays the question, without the button.
    fn play_alone(&mut self, player: PlayerId, stake: i64) {
        let current = self.current_mut();
        current.stake = stake;
        current.view.price = Some(stake);
        current.answerer = Some(player);
        self.show_question();
    }

    // ---- Auction ----

    fn start_auction(&mut self, opener: PlayerId, theme: String, nominal: i64) {
        self.auction_order = vec![opener];
        let others = self.by_score().into_iter().filter(|p| *p != opener);
        self.auction_order.extend(others);
        let step = self.pack.rules.auction_step.unwrap_or_else(|| {
            let cells = self.state.board.iter().flat_map(|t| &t.cells);
            cells.fold(0, |acc, cell| gcd(acc, cell.price))
        });
        let auction = Auction {
            theme,
            turn: opener,
            leader: None,
            high_bid: 0,
            all_in: false,
            min_bid: Some(nominal),
            step,
            can_pass: false,
            can_all_in: true,
            out: Vec::new(),
        };
        // A player who cannot raise plays at the nominal price.
        if self.score(opener) <= nominal {
            self.apply_bid(auction, Bid::Amount(nominal));
        } else {
            self.enter(Phase::Auction(auction), self.pack.rules.timers.auction);
        }
    }

    fn bid(&mut self, player: PlayerId, bid: Bid) -> Done {
        let Phase::Auction(auction) = &self.state.phase else {
            return Err(CommandError::WrongPhase);
        };
        its_turn(player, auction.turn)?;
        let score = self.score(player);
        let bid = match bid {
            Bid::Amount(amount) if amount == score => Bid::AllIn,
            other => other,
        };
        let allowed = match bid {
            Bid::Pass => auction.can_pass,
            Bid::AllIn => auction.can_all_in,
            Bid::Amount(amount) => auction.min_bid.is_some_and(|min| {
                (min..score).contains(&amount) && (amount - min) % auction.step == 0
            }),
        };
        if !allowed {
            return Err(CommandError::BadBid);
        }
        let auction = auction.clone();
        self.apply_bid(auction, bid);
        Ok(())
    }

    fn apply_bid(&mut self, mut auction: Auction, bid: Bid) {
        let player = auction.turn;
        match bid {
            Bid::Pass => auction.out.push(player),
            Bid::Amount(amount) => {
                auction.high_bid = amount;
                auction.leader = Some(player);
            }
            Bid::AllIn => {
                auction.high_bid = self.score(player);
                auction.leader = Some(player);
                auction.all_in = true;
            }
        }
        self.events.push(Event::BidMade { player, bid });
        for other in &self.auction_order {
            let beaten = self.score(*other) <= auction.high_bid;
            if beaten && auction.leader != Some(*other) && !auction.out.contains(other) {
                auction.out.push(*other);
            }
        }
        let order = &self.auction_order;
        let seat = order.iter().position(|p| *p == player).unwrap_or(0);
        let next = (1..=order.len())
            .map(|shift| order[(seat + shift) % order.len()])
            .find(|p| auction.leader != Some(*p) && !auction.out.contains(p));
        match (next, auction.leader) {
            (Some(next), _) => {
                let raise = auction.high_bid + auction.step;
                auction.turn = next;
                auction.min_bid = (!auction.all_in && raise <= self.score(next)).then_some(raise);
                auction.can_pass = true;
                auction.can_all_in = true;
                self.enter(Phase::Auction(auction), self.pack.rules.timers.auction);
            }
            (None, winner) => {
                let winner = winner.unwrap_or(player);
                self.events.push(Event::AuctionWon {
                    player: winner,
                    amount: auction.high_bid,
                });
                self.play_alone(winner, auction.high_bid);
            }
        }
    }

    // ---- Question and button ----

    fn show_question(&mut self) {
        self.events.push(Event::QuestionShown);
        let current = self.current();
        let question = current.view.clone();
        if self.state.round.kind == RoundKind::Final {
            let waiting = self.finalists.clone();
            self.enter_question(Phase::FinalAnswers { question, waiting });
        } else if let Some(player) = current.answerer {
            self.start_answer(player, Vec::new());
        } else if self.pack.rules.false_starts {
            self.enter_question(Phase::Reading { question });
        } else {
            let attempted = Vec::new();
            self.enter_question(Phase::Buzzing {
                question,
                attempted,
            });
        }
    }

    fn open_buttons(&mut self) {
        let phase = Phase::Buzzing {
            question: self.current().view.clone(),
            attempted: self.attempted(),
        };
        self.events.push(Event::ButtonsOpened);
        self.enter_question(phase);
    }

    /// Enters a phase whose timer waits for the clip.
    fn enter_question(&mut self, phase: Phase) {
        self.enter(phase, None);
        if self.current().media_done {
            self.start_question_timer();
        } else {
            self.state.media_playing = true;
        }
    }

    /// The clip is over or there was none.
    fn start_question_timer(&mut self) {
        self.state.media_playing = false;
        let timers = self.pack.rules.timers.clone();
        let current = self.current_mut();
        current.media_done = true;
        let reading = std::mem::take(&mut current.reading_ms);
        let own = current.question.time.map(millis);
        let whole = |base: Option<f64>| own.or_else(|| base.map(|s| millis(s) + reading));
        let ms = match self.state.phase {
            Phase::Reading { .. } if reading == 0 => return self.open_buttons(),
            Phase::Reading { .. } => Some(reading),
            Phase::Buzzing { ref attempted, .. } if !attempted.is_empty() => {
                // After a wrong answer the others get the rest, but not too little.
                let least = [own, timers.buzz.map(millis)].into_iter().flatten().min();
                least.map(|least| least.max(self.current().buzz_ms_left))
            }
            Phase::Buzzing { .. } => whole(timers.buzz),
            Phase::Answering { .. } => whole(timers.answer),
            Phase::FinalAnswers { .. } => whole(timers.final_answer),
            _ => return,
        };
        self.state.timer = ms.map(timer_ms);
    }

    fn buzz(&mut self, player: PlayerId) -> Done {
        let index = self.index(player);
        if !self.state.players[index].active {
            return Err(CommandError::WrongPhase);
        }
        match &mut self.state.phase {
            Phase::Reading { .. } => {
                let lock = self.pack.rules.timers.false_start.map_or(0, millis);
                self.state.players[index].locked_ms = lock;
                self.events.push(Event::FalseStart { player });
                Ok(())
            }
            Phase::Buzzing { attempted, .. } => {
                if attempted.contains(&player) {
                    return Err(CommandError::AlreadyAnswered);
                }
                if self.state.players[index].locked_ms > 0 {
                    return Err(CommandError::Locked);
                }
                self.events.push(Event::Buzzed { player });
                let left = self.state.timer.map_or(0, |t| t.remaining_ms);
                self.current_mut().buzz_ms_left = left;
                self.start_answer(player, Vec::new());
                Ok(())
            }
            Phase::Answering {
                player: answering,
                queue,
                ..
            } if self.pack.rules.queue_presses => {
                let current = self.current.as_ref();
                if current.is_some_and(|c| c.answerer.is_some()) {
                    return Err(CommandError::WrongPhase);
                }
                let attempted =
                    current.is_some_and(|c| c.attempts.iter().any(|a| a.player == player));
                if *answering == player || queue.contains(&player) || attempted {
                    return Err(CommandError::AlreadyAnswered);
                }
                if self.state.players[index].locked_ms > 0 {
                    return Err(CommandError::Locked);
                }
                queue.push(player);
                self.events.push(Event::Queued { player });
                Ok(())
            }
            _ => Err(CommandError::WrongPhase),
        }
    }

    // ---- Answer and judging ----

    fn start_answer(&mut self, player: PlayerId, queue: Vec<PlayerId>) {
        let phase = Phase::Answering {
            question: self.current().view.clone(),
            player,
            given: None,
            attempted: self.attempted(),
            queue,
        };
        if self.current().answerer.is_some() {
            self.enter_question(phase);
        } else {
            // The clip, if it is still playing, waits for the verdict.
            self.enter(phase, self.pack.rules.timers.answer);
        }
    }

    fn attempted(&self) -> Vec<PlayerId> {
        self.current().attempts.iter().map(|a| a.player).collect()
    }

    fn answer(&mut self, player: PlayerId, text: String) -> Done {
        let text = text.trim().to_owned();
        match &mut self.state.phase {
            Phase::Answering {
                player: answering,
                given,
                ..
            } => {
                its_turn(player, *answering)?;
                if self.state.timer.is_some_and(|t| t.remaining_ms == 0) {
                    return Err(CommandError::WrongPhase);
                }
                *given = Some(text.clone());
                match self.judge.rule(&self.current().question, &text) {
                    Ruling::Correct => self.answer_judged(true),
                    Ruling::Wrong => self.answer_judged(false),
                    Ruling::AskHost => {}
                }
                Ok(())
            }
            Phase::FinalAnswers { waiting, .. } => {
                if !waiting.contains(&player) {
                    return Err(CommandError::AlreadyAnswered);
                }
                waiting.retain(|p| *p != player);
                let everyone_done = waiting.is_empty();
                self.sheet(player).answer = Some(text);
                self.events.push(Event::FinalAnswerGiven { player });
                if everyone_done {
                    self.judge_next_finalist();
                }
                Ok(())
            }
            _ => Err(CommandError::WrongPhase),
        }
    }

    fn judge_by_host(&mut self, correct: bool) -> Done {
        match &self.state.phase {
            Phase::Answering { .. } => self.answer_judged(correct),
            Phase::FinalJudging { player, .. } => {
                let player = *player;
                self.finalist_judged(player, correct);
                self.judge_next_finalist();
            }
            _ => return Err(CommandError::WrongPhase),
        }
        Ok(())
    }

    fn answer_judged(&mut self, correct: bool) {
        let Phase::Answering {
            player,
            given,
            queue,
            ..
        } = &self.state.phase
        else {
            return;
        };
        let (player, given, mut queue) = (*player, given.clone(), queue.clone());
        self.record_attempt(player, correct, self.current().stake, given);
        let attempts = &self.current().attempts;
        let someone_left = self
            .active()
            .any(|p| attempts.iter().all(|a| a.player != p));
        if correct || self.current().answerer.is_some() || !someone_left {
            self.reveal();
        } else if queue.is_empty() {
            self.open_buttons();
        } else {
            let next = queue.remove(0);
            self.events.push(Event::Buzzed { player: next });
            self.start_answer(next, queue);
        }
    }

    fn record_attempt(
        &mut self,
        player: PlayerId,
        correct: bool,
        stake: i64,
        given: Option<String>,
    ) {
        let delta = self.delta(correct, stake);
        self.current_mut().attempts.push(Attempt {
            player,
            correct,
            stake,
            delta,
            given,
        });
        self.events.push(Event::Judged { player, correct });
        self.add_score(player, delta);
    }

    /// A player's own bet is always lost, the question price depends on the rules.
    fn delta(&self, correct: bool, stake: i64) -> i64 {
        let own_bet = self.state.round.kind == RoundKind::Final
            || self.current().question.kind == QuestionType::Auction;
        match correct {
            true => stake,
            false if own_bet || self.pack.rules.wrong_answer_penalty => -stake,
            false => 0,
        }
    }

    fn reveal(&mut self) {
        let current = self.current();
        let phase = Phase::Reveal {
            question: current.view.clone(),
            answer: current.question.answer.clone(),
            answer_media: current.question.answer_media.clone(),
            comment: current.question.comment.clone(),
            attempts: current.attempts.clone(),
        };
        self.events.push(Event::AnswerRevealed);
        self.enter(phase, self.pack.rules.timers.reveal);
    }

    fn after_question(&mut self) {
        if let Some(current) = self.current.take()
            && let Some(winner) = current.attempts.iter().find(|a| a.correct)
        {
            self.state.chooser = winner.player;
        }
        let round_over = self.state.round_timer.is_some_and(|t| t.remaining_ms == 0);
        let board_empty = self
            .state
            .board
            .iter()
            .all(|t| t.cells.iter().all(|c| c.played));
        if self.state.round.kind == RoundKind::Final {
            self.finish();
        } else if round_over || board_empty {
            self.next_round();
        } else {
            self.enter_choosing();
        }
    }

    // ---- Host corrections ----

    fn rejudge(&mut self, attempt: usize, correct: bool) -> Done {
        if !matches!(self.state.phase, Phase::Reveal { .. }) {
            return Err(CommandError::WrongPhase);
        }
        let Some(old) = self.current().attempts.get(attempt).cloned() else {
            return Err(CommandError::Unavailable);
        };
        if old.correct == correct {
            return Ok(());
        }
        let delta = self.delta(correct, old.stake);
        let fixed = &mut self.current_mut().attempts[attempt];
        fixed.correct = correct;
        fixed.delta = delta;
        let player = old.player;
        self.events.push(Event::Judged { player, correct });
        self.add_score(player, delta - old.delta);
        let updated = self.current().attempts.clone();
        if let Phase::Reveal { attempts, .. } = &mut self.state.phase {
            *attempts = updated;
        }
        Ok(())
    }

    fn cancel_question(&mut self) -> Done {
        if self.current.is_none() {
            return Err(CommandError::WrongPhase);
        }
        self.refund();
        self.events.push(Event::QuestionCancelled);
        self.after_question();
        Ok(())
    }

    fn refund(&mut self) {
        let attempts = match &mut self.current {
            Some(current) => std::mem::take(&mut current.attempts),
            None => return,
        };
        for attempt in attempts {
            self.add_score(attempt.player, -attempt.delta);
        }
    }

    fn set_chooser(&mut self, player: PlayerId) -> Done {
        if !self.state.players.iter().any(|p| p.id == player) {
            return Err(CommandError::UnknownPlayer);
        }
        let is_final = self.state.round.kind == RoundKind::Final;
        let active = self.active().any(|p| p == player);
        match &mut self.state.phase {
            Phase::RoundIntro if !is_final && active => {}
            Phase::Choosing { player: chooser } if active => *chooser = player,
            _ => return Err(CommandError::WrongPhase),
        }
        self.state.chooser = player;
        Ok(())
    }

    fn set_score(&mut self, player: PlayerId, score: i64) -> Done {
        if !self.state.players.iter().any(|p| p.id == player) {
            return Err(CommandError::UnknownPlayer);
        }
        // Bets already made and the list of finalists depend on the score.
        let bets_depend = match self.state.phase {
            Phase::Auction(_) | Phase::GameOver { .. } => true,
            Phase::Reveal { .. } => false,
            _ => self.state.round.kind == RoundKind::Final,
        };
        if bets_depend {
            return Err(CommandError::WrongPhase);
        }
        self.add_score(player, score - self.score(player));
        Ok(())
    }

    // ---- Final ----

    fn remove_final_theme(&mut self, player: PlayerId, theme: usize) -> Done {
        let Phase::FinalThemes {
            player: turn,
            themes,
        } = &self.state.phase
        else {
            return Err(CommandError::WrongPhase);
        };
        its_turn(player, *turn)?;
        if themes.get(theme).is_none_or(|t| t.removed) {
            return Err(CommandError::Unavailable);
        }
        self.final_theme_removed(theme);
        Ok(())
    }

    fn final_theme_removed(&mut self, theme: usize) {
        let Phase::FinalThemes { themes, .. } = &self.state.phase else {
            return;
        };
        let mut themes = themes.clone();
        themes[theme].removed = true;
        self.events.push(Event::FinalThemeRemoved { theme });
        let removed = themes.iter().filter(|t| t.removed).count();
        if removed + 1 == themes.len() {
            let last = themes.iter().position(|t| !t.removed).unwrap_or(0);
            self.start_final_bets(last);
        } else {
            let player = self.finalists[removed % self.finalists.len()];
            self.enter(
                Phase::FinalThemes { player, themes },
                self.pack.rules.timers.final_theme,
            );
        }
    }

    fn start_final_bets(&mut self, theme: usize) {
        // Only the chosen theme is left, and it will be played.
        self.themes = vec![self.themes[theme].clone()];
        self.sheets = self
            .finalists
            .iter()
            .map(|player| FinalSheet {
                player: *player,
                bet: None,
                answer: None,
            })
            .collect();
        self.judged = 0;
        self.enter(
            Phase::FinalBets {
                theme: self.themes[0].name.clone(),
                waiting: self.finalists.clone(),
            },
            self.pack.rules.timers.final_bet,
        );
    }

    fn final_bet(&mut self, player: PlayerId, amount: i64) -> Done {
        let score = self.score(player);
        let Phase::FinalBets { waiting, .. } = &mut self.state.phase else {
            return Err(CommandError::WrongPhase);
        };
        if !waiting.contains(&player) {
            return Err(CommandError::NotYourTurn);
        }
        if !(1..=score).contains(&amount) {
            return Err(CommandError::BadBid);
        }
        waiting.retain(|p| *p != player);
        let everyone_done = waiting.is_empty();
        self.sheet(player).bet = Some(amount);
        self.events.push(Event::FinalBetPlaced { player });
        if everyone_done {
            self.show_final_question();
        }
        Ok(())
    }

    fn show_final_question(&mut self) {
        let theme = &self.themes[0];
        let (question, name) = (theme.questions[0].clone(), theme.name.clone());
        self.set_current(question, name, None);
        self.show_question();
    }

    /// Opens the answers from the lowest score to the highest.
    fn judge_next_finalist(&mut self) {
        while let Some(sheet) = self.sheets.get(self.judged) {
            let player = sheet.player;
            let given = sheet.answer.clone().unwrap_or_default();
            let ruling = if given.is_empty() {
                Ruling::Wrong
            } else {
                self.judge.rule(&self.current().question, &given)
            };
            match ruling {
                Ruling::Correct => self.finalist_judged(player, true),
                Ruling::Wrong => self.finalist_judged(player, false),
                Ruling::AskHost => {
                    let question = self.current().view.clone();
                    self.enter(
                        Phase::FinalJudging {
                            question,
                            player,
                            given,
                        },
                        None,
                    );
                    return;
                }
            }
        }
        self.reveal();
    }

    fn finalist_judged(&mut self, player: PlayerId, correct: bool) {
        self.judged += 1;
        let sheet = self.sheet(player).clone();
        self.record_attempt(player, correct, sheet.bet.unwrap_or(1), sheet.answer);
    }

    // ---- Helpers ----

    fn enter(&mut self, phase: Phase, seconds: Option<f64>) {
        self.state.phase = phase;
        self.state.timer = seconds.map(timer);
        self.state.media_playing = false;
    }

    /// These phases only start after `set_current`.
    fn current(&self) -> &Current {
        self.current.as_ref().expect("a question is being played")
    }

    fn current_mut(&mut self) -> &mut Current {
        self.current.as_mut().expect("a question is being played")
    }

    fn sheet(&mut self, player: PlayerId) -> &mut FinalSheet {
        self.sheets
            .iter_mut()
            .find(|s| s.player == player)
            .expect("player is in the final")
    }

    fn index(&self, player: PlayerId) -> usize {
        self.state
            .players
            .iter()
            .position(|p| p.id == player)
            .expect("player is in the game")
    }

    fn score(&self, player: PlayerId) -> i64 {
        self.state.players[self.index(player)].score
    }

    fn add_score(&mut self, player: PlayerId, delta: i64) {
        if delta == 0 {
            return;
        }
        let index = self.index(player);
        let score = &mut self.state.players[index].score;
        *score += delta;
        let score = *score;
        self.events.push(Event::ScoreChanged {
            player,
            delta,
            score,
        });
    }

    fn active(&self) -> impl Iterator<Item = PlayerId> {
        self.state.players.iter().filter(|p| p.active).map(|p| p.id)
    }

    /// Players of the round from the lowest score to the highest; ties keep seat order.
    fn by_score(&self) -> Vec<PlayerId> {
        let mut players: Vec<PlayerId> = self.active().collect();
        players.sort_by_key(|p| self.score(*p));
        players
    }
}

fn its_turn(player: PlayerId, expected: PlayerId) -> Done {
    if player == expected {
        Ok(())
    } else {
        Err(CommandError::NotYourTurn)
    }
}

fn millis(seconds: f64) -> u64 {
    (seconds * 1000.0) as u64
}

fn timer(seconds: f64) -> Timer {
    timer_ms(millis(seconds))
}

fn timer_ms(ms: u64) -> Timer {
    Timer {
        remaining_ms: ms,
        total_ms: ms,
    }
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { gcd(b, a % b) }
}
