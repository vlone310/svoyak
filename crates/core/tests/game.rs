use std::time::Duration;

use svoyak_core::*;

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/example");
const A: PlayerId = PlayerId(1);
const B: PlayerId = PlayerId(2);
const C: PlayerId = PlayerId(3);

fn players() -> Vec<(PlayerId, String)> {
    vec![(A, "Аня".into()), (B, "Боря".into()), (C, "Вера".into())]
}

fn example() -> Pack {
    Pack::load(EXAMPLE).unwrap()
}

/// A game on the example pack, past the intro.
fn started(pack: Pack) -> Game {
    let mut game = Game::new(pack, players()).unwrap();
    go(&mut game);
    game
}

fn go(game: &mut Game) {
    game.host(HostCommand::Continue).unwrap();
}

fn judge(game: &mut Game, correct: bool) -> Vec<Event> {
    game.host(HostCommand::Judge { correct }).unwrap()
}

fn choose(game: &mut Game, theme: usize, question: usize) {
    let Phase::Choosing { player } = game.state().phase else {
        panic!("not picking a question: {:?}", game.state().phase);
    };
    let command = PlayerCommand::Choose { theme, question };
    game.player(player, command).unwrap();
}

fn buzz(game: &mut Game, player: PlayerId) {
    game.player(player, PlayerCommand::Buzz).unwrap();
}

/// A normal question that `player` answers right.
fn win(game: &mut Game, theme: usize, question: usize, player: PlayerId) {
    choose(game, theme, question);
    buzz(game, player);
    judge(game, true);
    go(game);
}

fn bid(game: &mut Game, player: PlayerId, bid: Bid) -> Result<Vec<Event>, CommandError> {
    game.player(player, PlayerCommand::Bid { bid })
}

fn set_score(game: &mut Game, player: PlayerId, score: i64) {
    game.host(HostCommand::SetScore { player, score }).unwrap();
}

fn scores(game: &Game) -> Vec<i64> {
    game.state().players.iter().map(|p| p.score).collect()
}

fn secs(game: &mut Game, seconds: u64) -> Vec<Event> {
    game.advance(Duration::from_secs(seconds))
}

#[test]
fn full_game_from_first_round_to_final() {
    let mut game = started(example());

    // Round 1. B is wrong, C is right and gets the turn.
    choose(&mut game, 0, 0);
    buzz(&mut game, B);
    judge(&mut game, false);
    buzz(&mut game, C);
    judge(&mut game, true);
    go(&mut game);
    assert_eq!(scores(&game), [0, -100, 100]);
    assert_eq!(game.state().chooser, C);

    // A cat in the bag with its own theme and price goes to A.
    choose(&mut game, 2, 1);
    let Phase::CatRecipient {
        theme, candidates, ..
    } = &game.state().phase
    else {
        panic!("expected a cat in the bag");
    };
    assert_eq!(
        (theme.as_str(), &candidates[..]),
        ("Градусники", &[A, B][..])
    );
    game.player(C, PlayerCommand::GiveCat { to: A }).unwrap();
    judge(&mut game, true);
    go(&mut game);
    assert_eq!(scores(&game), [300, -100, 100]);

    // Auction: A bids 200, nobody can afford to raise.
    choose(&mut game, 1, 1);
    bid(&mut game, A, Bid::Amount(200)).unwrap();
    judge(&mut game, false);
    go(&mut game);
    assert_eq!(scores(&game), [100, -100, 100]);

    for (theme, question, player) in [
        (0, 1, A),
        (0, 2, B),
        (1, 0, B),
        (1, 2, C),
        (2, 0, A),
        (2, 2, B),
    ] {
        win(&mut game, theme, question, player);
    }
    assert_eq!(scores(&game), [400, 600, 400]);

    // The lowest score starts round 2; on a tie, the earlier seat.
    assert_eq!(game.state().round.name, "Второй раунд");
    assert_eq!(game.state().phase, Phase::RoundIntro);
    go(&mut game);
    assert_eq!(game.state().phase, Phase::Choosing { player: A });

    // A cat without a price: the receiver picks the lowest or the highest.
    choose(&mut game, 0, 2);
    game.player(A, PlayerCommand::GiveCat { to: B }).unwrap();
    let error = game.player(B, PlayerCommand::SetCatPrice { price: 400 });
    assert_eq!(error, Err(CommandError::BadBid));
    game.player(B, PlayerCommand::SetCatPrice { price: 600 })
        .unwrap();
    judge(&mut game, false);
    go(&mut game);
    assert_eq!(scores(&game), [400, 0, 400]);

    for (theme, question, player) in [(0, 0, A), (0, 1, C), (1, 0, C), (1, 1, A), (1, 2, C)] {
        win(&mut game, theme, question, player);
    }
    assert_eq!(scores(&game), [1000, 0, 1600]);

    // Final: B has zero and does not qualify, themes are removed starting from the lowest score.
    assert_eq!(game.state().round.kind, RoundKind::Final);
    let active: Vec<bool> = game.state().players.iter().map(|p| p.active).collect();
    assert_eq!(active, [true, false, true]);
    go(&mut game);
    game.player(A, PlayerCommand::RemoveFinalTheme { theme: 0 })
        .unwrap();
    let again = game.player(C, PlayerCommand::RemoveFinalTheme { theme: 0 });
    assert_eq!(again, Err(CommandError::Unavailable));
    game.player(C, PlayerCommand::RemoveFinalTheme { theme: 2 })
        .unwrap();

    let too_much = game.player(A, PlayerCommand::FinalBet { amount: 1001 });
    assert_eq!(too_much, Err(CommandError::BadBid));
    game.player(A, PlayerCommand::FinalBet { amount: 1000 })
        .unwrap();
    // Only the host sees the bet.
    assert!(
        !serde_json::to_string(game.state())
            .unwrap()
            .contains("bet\":1000")
    );
    assert_eq!(game.host_state().final_sheets[0].bet, Some(1000));
    game.player(C, PlayerCommand::FinalBet { amount: 700 })
        .unwrap();

    for (player, text) in [(C, "Репин"), (A, "Айвазовский")] {
        game.player(player, PlayerCommand::Answer { text: text.into() })
            .unwrap();
    }
    // The lowest score is judged first.
    assert!(
        matches!(&game.state().phase, Phase::FinalJudging { player: A, given, .. } if given == "Айвазовский")
    );
    judge(&mut game, true);
    judge(&mut game, false);
    assert_eq!(scores(&game), [2000, 0, 900]);
    let Phase::Reveal { answer, .. } = &game.state().phase else {
        panic!("expected the answer to be revealed");
    };
    assert_eq!(answer, "Иван Айвазовский");
    go(&mut game);
    assert_eq!(game.state().phase, Phase::GameOver { winners: vec![A] });
    assert!(game.host_state().actions.is_empty());
}

#[test]
fn game_never_stalls_when_nobody_acts() {
    let mut pack = example();
    pack.rules.timers.reveal = Some(5.0);
    let mut game = Game::new(pack, players()).unwrap();
    for _ in 0..500 {
        secs(&mut game, 10);
        // Cats and auctions skip the button, and only the host judges answers.
        if matches!(game.state().phase, Phase::Answering { .. }) {
            judge(&mut game, false);
        }
    }
    // Nobody has points, so there is no final.
    assert!(matches!(game.state().phase, Phase::GameOver { .. }));
}

#[test]
fn answer_is_hidden_from_players_until_reveal() {
    let mut pack = example();
    pack.rules.false_starts = true;
    let mut game = started(pack);
    choose(&mut game, 0, 1);
    for _ in 0..2 {
        let public = serde_json::to_string(game.state()).unwrap();
        assert!(
            !public.contains("Леонов") && !public.contains("1965"),
            "{public}"
        );
        assert_eq!(game.host_state().answer.unwrap().answer, "Алексей Леонов");
        go(&mut game);
    }
    assert!(
        serde_json::to_string(game.state())
            .unwrap()
            .contains("Леонов")
    );
}

#[test]
fn state_and_commands_survive_json() {
    let mut game = started(example());
    let command: PlayerCommand =
        serde_json::from_str(r#"{"type":"choose","theme":1,"question":1}"#).unwrap();
    game.player(A, command).unwrap();
    let host = game.host_state();
    let json = serde_json::to_string(&host).unwrap();
    assert_eq!(serde_json::from_str::<HostState>(&json).unwrap(), host);
}

#[test]
fn false_start_locks_the_button() {
    let mut pack = example();
    pack.rules.false_starts = true;
    let mut game = started(pack);
    choose(&mut game, 0, 0);
    let events = game.player(B, PlayerCommand::Buzz).unwrap();
    assert_eq!(events, [Event::FalseStart { player: B }]);
    go(&mut game);
    assert_eq!(
        game.player(B, PlayerCommand::Buzz),
        Err(CommandError::Locked)
    );
    secs(&mut game, 2);
    buzz(&mut game, B);
    assert_eq!(
        game.player(C, PlayerCommand::Buzz),
        Err(CommandError::WrongPhase)
    );
}

#[test]
fn wrong_player_cannot_buzz_twice_and_everyone_wrong_reveals() {
    let mut game = started(example());
    choose(&mut game, 0, 0);
    buzz(&mut game, B);
    judge(&mut game, false);
    assert_eq!(
        game.player(B, PlayerCommand::Buzz),
        Err(CommandError::AlreadyAnswered)
    );
    for player in [A, C] {
        buzz(&mut game, player);
        judge(&mut game, false);
    }
    assert!(matches!(game.state().phase, Phase::Reveal { .. }));
    go(&mut game);
    // Nobody was right, so the same player picks again.
    assert_eq!(game.state().phase, Phase::Choosing { player: A });
    assert_eq!(scores(&game), [-100, -100, -100]);
}

#[test]
fn queued_press_answers_next() {
    let mut pack = example();
    pack.rules.queue_presses = true;
    let mut game = started(pack);
    choose(&mut game, 0, 0);
    for player in [B, C, A] {
        buzz(&mut game, player);
    }
    assert_eq!(
        game.player(C, PlayerCommand::Buzz),
        Err(CommandError::AlreadyAnswered)
    );
    judge(&mut game, false);
    assert!(
        matches!(&game.state().phase, Phase::Answering { player: C, queue, attempted, .. } if queue == &[A] && attempted == &[B])
    );
}

#[test]
fn answer_timeout_waits_for_host() {
    let mut game = started(example());
    choose(&mut game, 0, 0);
    buzz(&mut game, B);
    assert_eq!(secs(&mut game, 60), [Event::TimeUp { player: B }]);
    assert!(secs(&mut game, 60).is_empty());
    let late = game.player(
        B,
        PlayerCommand::Answer {
            text: "Меркурий".into(),
        },
    );
    assert_eq!(late, Err(CommandError::WrongPhase));
    judge(&mut game, true);
    assert_eq!(scores(&game), [0, 100, 0]);
}

#[test]
fn long_and_short_steps_are_equal() {
    let mut pack = example();
    pack.rules.timers.reading = Some(3.0);
    pack.rules.timers.reveal = Some(3.0);
    pack.rules.timers.round = Some(100.0);
    let mut long = Game::new(pack.clone(), players()).unwrap();
    let mut short = Game::new(pack, players()).unwrap();
    let mut seen = Vec::new();
    for _ in 0..12_000 {
        seen.extend(short.advance(Duration::from_millis(10)));
    }
    assert_eq!(secs(&mut long, 120), seen);
    assert_eq!(long.state(), short.state());
}

#[test]
fn pause_stops_time_and_moves() {
    let mut game = started(example());
    game.host(HostCommand::Pause).unwrap();
    let before = game.state().clone();
    assert!(secs(&mut game, 100).is_empty());
    let choose_paused = game.player(
        A,
        PlayerCommand::Choose {
            theme: 0,
            question: 0,
        },
    );
    assert_eq!(choose_paused, Err(CommandError::Paused));
    assert_eq!(game.state(), &before);
    assert_eq!(game.host_state().actions, [HostCommand::Resume]);
    game.host(HostCommand::Resume).unwrap();
    choose(&mut game, 0, 0);
}

#[test]
fn round_timer_ends_round_after_current_question() {
    let mut pack = example();
    pack.rules.timers.round = Some(10.0);
    let mut game = started(pack);
    choose(&mut game, 0, 0);
    assert_eq!(secs(&mut game, 11), [Event::RoundTimeUp]);
    assert!(matches!(game.state().phase, Phase::Buzzing { .. }));
    go(&mut game);
    go(&mut game);
    assert_eq!(game.state().round.index, 1);
}

#[test]
fn auction_goes_from_lowest_score_and_all_in_beats_only_all_in() {
    let mut game = started(example());
    set_score(&mut game, A, 1000);
    set_score(&mut game, B, 1550);
    set_score(&mut game, C, 1200);
    choose(&mut game, 1, 1);

    assert_eq!(bid(&mut game, A, Bid::Pass), Err(CommandError::BadBid));
    assert_eq!(
        bid(&mut game, A, Bid::Amount(100)),
        Err(CommandError::BadBid)
    );
    assert_eq!(
        bid(&mut game, A, Bid::Amount(250)),
        Err(CommandError::BadBid)
    );
    bid(&mut game, A, Bid::Amount(300)).unwrap();
    // After the opener, the player with the lower score bids.
    assert_eq!(bid(&mut game, B, Bid::Pass), Err(CommandError::NotYourTurn));
    assert_eq!(
        bid(&mut game, C, Bid::Amount(300)),
        Err(CommandError::BadBid)
    );
    bid(&mut game, C, Bid::AllIn).unwrap();
    // A is out, B can only go all in or pass.
    let Phase::Auction(auction) = &game.state().phase else {
        panic!("expected an auction");
    };
    assert_eq!(
        (auction.turn, auction.min_bid, &auction.out[..]),
        (B, None, &[A][..])
    );
    assert_eq!(
        bid(&mut game, B, Bid::Amount(1300)),
        Err(CommandError::BadBid)
    );
    let events = bid(&mut game, B, Bid::AllIn).unwrap();
    assert!(events.contains(&Event::AuctionWon {
        player: B,
        amount: 1550
    }));
    judge(&mut game, false);
    assert_eq!(scores(&game), [1000, 0, 1200]);
}

#[test]
fn poor_opener_plays_auction_at_nominal() {
    let mut game = started(example());
    choose(&mut game, 1, 1);
    assert!(matches!(
        game.state().phase,
        Phase::Answering { player: A, .. }
    ));
    judge(&mut game, true);
    assert_eq!(scores(&game), [200, 0, 0]);
}

#[test]
fn host_can_fix_a_verdict_and_cancel_a_question() {
    let mut game = started(example());
    choose(&mut game, 0, 0);
    buzz(&mut game, B);
    judge(&mut game, false);
    buzz(&mut game, C);
    judge(&mut game, true);
    game.host(HostCommand::Rejudge {
        attempt: 0,
        correct: true,
    })
    .unwrap();
    assert_eq!(scores(&game), [0, 100, 100]);
    game.host(HostCommand::Rejudge {
        attempt: 1,
        correct: false,
    })
    .unwrap();
    assert_eq!(scores(&game), [0, 100, -100]);
    go(&mut game);
    assert_eq!(game.state().chooser, B);

    choose(&mut game, 0, 1);
    buzz(&mut game, A);
    judge(&mut game, false);
    assert_eq!(scores(&game), [-200, 100, -100]);
    game.host(HostCommand::CancelQuestion).unwrap();
    assert_eq!(scores(&game), [0, 100, -100]);
    assert_eq!(game.state().phase, Phase::Choosing { player: B });
}

/// Takes the game straight to the final with the given scores.
fn at_final(pack: Pack, score: [i64; 3]) -> Game {
    let mut game = started(pack);
    for (player, score) in [A, B, C].into_iter().zip(score) {
        set_score(&mut game, player, score);
    }
    game.host(HostCommand::EndRound).unwrap();
    game.host(HostCommand::EndRound).unwrap();
    assert_eq!(game.state().round.kind, RoundKind::Final);
    game
}

#[test]
fn tie_is_settled_by_tiebreak_among_leaders() {
    let mut game = at_final(example(), [500, 500, 100]);
    go(&mut game);
    secs(&mut game, 20);
    secs(&mut game, 20);
    // Nobody made a bet, so everyone bet 1, and nobody answered either.
    secs(&mut game, 30);
    secs(&mut game, 60);
    assert_eq!(scores(&game), [499, 499, 99]);
    go(&mut game);

    assert_eq!(game.state().round.kind, RoundKind::Tiebreak);
    go(&mut game);
    choose(&mut game, 0, 0);
    assert_eq!(
        game.player(C, PlayerCommand::Buzz),
        Err(CommandError::WrongPhase)
    );
    buzz(&mut game, B);
    judge(&mut game, true);
    go(&mut game);
    game.host(HostCommand::EndRound).unwrap();
    assert_eq!(game.state().phase, Phase::GameOver { winners: vec![B] });
}

#[test]
fn judge_can_be_replaced() {
    struct Exact;
    impl Judge for Exact {
        fn rule(&self, question: &Question, answer: &str) -> Ruling {
            if question.answer == answer {
                Ruling::Correct
            } else {
                Ruling::Wrong
            }
        }
    }
    let mut game = Game::with_judge(example(), players(), Box::new(Exact)).unwrap();
    go(&mut game);
    choose(&mut game, 0, 0);
    buzz(&mut game, A);
    game.player(
        A,
        PlayerCommand::Answer {
            text: "Венера".into(),
        },
    )
    .unwrap();
    buzz(&mut game, B);
    game.player(
        B,
        PlayerCommand::Answer {
            text: " Меркурий ".into(),
        },
    )
    .unwrap();
    assert_eq!(scores(&game), [-100, 100, 0]);
}

/// Every command from `actions` really works.
#[test]
fn offered_host_actions_work() {
    let script: [fn(&mut Game); 5] = [
        |_| {},
        go,
        |g| choose(g, 0, 0),
        |g| buzz(g, A),
        |g| drop(judge(g, true)),
    ];
    for steps in 1..=script.len() {
        let at = || {
            let mut game = Game::new(example(), players()).unwrap();
            script[..steps].iter().for_each(|step| step(&mut game));
            game
        };
        let actions = at().host_state().actions;
        assert!(actions.contains(&HostCommand::Pause));
        for action in actions {
            assert!(at().host(action.clone()).is_ok(), "{steps}: {action:?}");
        }
    }
}

#[test]
fn bad_players_are_rejected() {
    let twice = vec![(A, "Аня".into()), (A, "Боря".into())];
    assert_eq!(
        Game::new(example(), vec![]).err(),
        Some(CommandError::BadPlayers)
    );
    assert_eq!(
        Game::new(example(), twice).err(),
        Some(CommandError::BadPlayers)
    );
}

#[test]
fn host_sets_who_picks_next() {
    let mut game = Game::new(example(), players()).unwrap();
    game.host(HostCommand::SetChooser { player: C }).unwrap();
    go(&mut game);
    assert_eq!(game.state().phase, Phase::Choosing { player: C });
    game.host(HostCommand::SetChooser { player: B }).unwrap();
    assert_eq!(game.state().phase, Phase::Choosing { player: B });
    choose(&mut game, 0, 0);
    let late = game.host(HostCommand::SetChooser { player: A });
    assert_eq!(late, Err(CommandError::WrongPhase));
}

#[test]
fn every_command_is_rejected_outside_its_phase() {
    let everything = [
        PlayerCommand::Choose {
            theme: 0,
            question: 0,
        },
        PlayerCommand::Buzz,
        PlayerCommand::GiveCat { to: B },
        PlayerCommand::SetCatPrice { price: 100 },
        PlayerCommand::Bid { bid: Bid::AllIn },
        PlayerCommand::Answer { text: "?".into() },
        PlayerCommand::RemoveFinalTheme { theme: 0 },
        PlayerCommand::FinalBet { amount: 1 },
    ];
    let mut game = Game::new(example(), players()).unwrap();
    let before = game.state().clone();
    for command in everything {
        let result = game.player(A, command.clone());
        assert_eq!(result, Err(CommandError::WrongPhase), "{command:?}");
    }
    for command in [
        HostCommand::Judge { correct: true },
        HostCommand::Rejudge {
            attempt: 0,
            correct: true,
        },
        HostCommand::CancelQuestion,
    ] {
        let result = game.host(command.clone());
        assert_eq!(result, Err(CommandError::WrongPhase), "{command:?}");
    }
    go(&mut game);
    assert_eq!(
        game.host(HostCommand::Continue),
        Err(CommandError::WrongPhase)
    );
    game.host(HostCommand::Pause).unwrap();
    assert_eq!(game.host(HostCommand::EndRound), Err(CommandError::Paused));
    game.host(HostCommand::Resume).unwrap();
    assert_eq!(game.state().players, before.players);
}

#[test]
fn unknown_players_and_cells_are_rejected() {
    let stranger = PlayerId(9);
    let mut game = started(example());
    assert_eq!(
        game.player(stranger, PlayerCommand::Buzz),
        Err(CommandError::UnknownPlayer)
    );
    for command in [
        HostCommand::SetChooser { player: stranger },
        HostCommand::SetScore {
            player: stranger,
            score: 1,
        },
    ] {
        assert_eq!(game.host(command), Err(CommandError::UnknownPlayer));
    }
    let not_mine = game.player(
        B,
        PlayerCommand::Choose {
            theme: 0,
            question: 0,
        },
    );
    assert_eq!(not_mine, Err(CommandError::NotYourTurn));
    win(&mut game, 0, 0, A);
    for (theme, question) in [(0, 0), (0, 9), (9, 0)] {
        let result = game.player(A, PlayerCommand::Choose { theme, question });
        assert_eq!(result, Err(CommandError::Unavailable));
    }
}

#[test]
fn invalid_pack_cannot_start() {
    let mut pack = example();
    pack.rounds.clear();
    assert_eq!(
        Game::new(pack, players()).err(),
        Some(CommandError::BadPack)
    );
}

#[test]
fn cat_goes_to_an_opponent_unless_rules_allow_self() {
    let mut game = started(example());
    choose(&mut game, 2, 1);
    let to_self = game.player(A, PlayerCommand::GiveCat { to: A });
    assert_eq!(to_self, Err(CommandError::BadRecipient));

    let mut pack = example();
    pack.rules.cat_to_self = true;
    let mut game = started(pack);
    choose(&mut game, 2, 1);
    game.player(A, PlayerCommand::GiveCat { to: A }).unwrap();
    assert!(matches!(
        game.state().phase,
        Phase::Answering { player: A, .. }
    ));

    // With no opponents the cat stays with the only player.
    let mut solo = Game::new(example(), vec![(A, "Аня".into())]).unwrap();
    go(&mut solo);
    choose(&mut solo, 2, 1);
    assert!(matches!(
        solo.state().phase,
        Phase::Answering { player: A, .. }
    ));
}

#[test]
fn auction_timeouts_bid_nominal_and_then_pass() {
    let mut game = started(example());
    for player in [A, B, C] {
        set_score(&mut game, player, 1000);
    }
    choose(&mut game, 1, 1);
    let blocked = game.host(HostCommand::SetScore {
        player: A,
        score: 0,
    });
    assert_eq!(blocked, Err(CommandError::WrongPhase));
    let first = secs(&mut game, 20);
    assert_eq!(
        first,
        [Event::BidMade {
            player: A,
            bid: Bid::Amount(200)
        }]
    );
    bid(&mut game, B, Bid::Pass).unwrap();
    let last = secs(&mut game, 20);
    assert!(last.contains(&Event::BidMade {
        player: C,
        bid: Bid::Pass
    }));
    assert!(last.contains(&Event::AuctionWon {
        player: A,
        amount: 200
    }));
}

#[test]
fn penalty_can_be_turned_off_but_own_bets_are_still_lost() {
    let mut pack = example();
    pack.rules.wrong_answer_penalty = false;
    let mut game = started(pack);
    choose(&mut game, 0, 0);
    buzz(&mut game, A);
    judge(&mut game, false);
    assert_eq!(scores(&game), [0, 0, 0]);
    game.host(HostCommand::CancelQuestion).unwrap();
    choose(&mut game, 1, 1);
    judge(&mut game, false);
    assert_eq!(scores(&game), [-200, 0, 0]);
}

#[test]
fn queue_respects_locks_attempts_and_solo_questions() {
    let mut pack = example();
    pack.rules.queue_presses = true;
    pack.rules.false_starts = true;
    let mut game = started(pack);
    choose(&mut game, 0, 0);
    buzz(&mut game, C); // false start
    go(&mut game);
    buzz(&mut game, A);
    assert_eq!(
        game.player(C, PlayerCommand::Buzz),
        Err(CommandError::Locked)
    );
    judge(&mut game, false);
    buzz(&mut game, B);
    assert_eq!(
        game.player(A, PlayerCommand::Buzz),
        Err(CommandError::AlreadyAnswered)
    );
    judge(&mut game, true);
    go(&mut game);

    choose(&mut game, 1, 1);
    assert_eq!(
        game.player(C, PlayerCommand::Buzz),
        Err(CommandError::WrongPhase)
    );
}

#[test]
fn typed_answer_in_a_round_waits_for_the_host() {
    let mut game = started(example());
    choose(&mut game, 0, 0);
    buzz(&mut game, B);
    let answer = PlayerCommand::Answer {
        text: "Меркурий".into(),
    };
    assert_eq!(
        game.player(A, answer.clone()),
        Err(CommandError::NotYourTurn)
    );
    game.player(B, answer).unwrap();
    assert!(
        matches!(&game.state().phase, Phase::Answering { given: Some(text), .. } if text == "Меркурий")
    );
    judge(&mut game, true);
    // Repeating the same verdict changes nothing, a missing attempt is an error.
    let same = game.host(HostCommand::Rejudge {
        attempt: 0,
        correct: true,
    });
    assert_eq!(same, Ok(vec![]));
    let missing = game.host(HostCommand::Rejudge {
        attempt: 5,
        correct: true,
    });
    assert_eq!(missing, Err(CommandError::Unavailable));
    assert_eq!(scores(&game), [0, 100, 0]);
}

#[test]
fn single_theme_final_starts_with_bets_and_uses_the_judge() {
    struct Generous;
    impl Judge for Generous {
        fn rule(&self, _: &Question, _: &str) -> Ruling {
            Ruling::Correct
        }
    }
    let mut pack = example();
    pack.rounds.truncate(1);
    pack.final_round.as_mut().unwrap().themes.truncate(1);
    let mut game = Game::with_judge(pack, players(), Box::new(Generous)).unwrap();
    set_score(&mut game, A, 300);
    set_score(&mut game, B, 200);
    game.host(HostCommand::EndRound).unwrap();
    assert_eq!(
        game.host(HostCommand::EndRound),
        Err(CommandError::WrongPhase)
    );
    go(&mut game);
    assert!(matches!(game.state().phase, Phase::FinalBets { .. }));
    // C has no points and is not in the final.
    let outsider = game.player(C, PlayerCommand::FinalBet { amount: 1 });
    assert_eq!(outsider, Err(CommandError::NotYourTurn));
    game.player(A, PlayerCommand::FinalBet { amount: 100 })
        .unwrap();
    game.player(B, PlayerCommand::FinalBet { amount: 200 })
        .unwrap();
    let answer = PlayerCommand::Answer {
        text: "Чайковский".into(),
    };
    game.player(A, answer.clone()).unwrap();
    assert_eq!(
        game.player(A, answer.clone()),
        Err(CommandError::AlreadyAnswered)
    );
    game.player(B, answer).unwrap();
    assert_eq!(scores(&game), [400, 400, 0]);
}

fn total(game: &Game) -> Option<u64> {
    game.state().timer.map(|t| t.total_ms)
}

/// The example with a clip in the first question.
fn with_clip() -> Pack {
    let mut pack = example();
    let question = &mut pack.rounds[0].themes[0].questions[0];
    question.text.clear();
    question.media.audio = Some("song.mp3".into());
    pack
}

#[test]
fn players_may_press_at_once_and_time_depends_on_the_question() {
    let mut pack = example();
    let questions = &mut pack.rounds[0].themes[0].questions;
    questions[0].text = "а".repeat(30);
    questions[1].text = "а".repeat(300);
    questions[2].time = Some(45.0);
    let mut game = started(pack);
    for expected in [14_000, 32_000, 45_000] {
        let question = game.state().board[0].cells.iter().position(|c| !c.played);
        choose(&mut game, 0, question.unwrap());
        assert!(matches!(game.state().phase, Phase::Buzzing { .. }));
        assert_eq!(total(&game), Some(expected));
        secs(&mut game, 60);
        assert!(matches!(game.state().phase, Phase::Reveal { .. }));
        go(&mut game);
    }
}

#[test]
fn after_a_wrong_answer_the_rest_keep_their_time() {
    let mut pack = example();
    pack.rounds[0].themes[0].questions[0].text = "а".repeat(300);
    let mut game = started(pack);
    choose(&mut game, 0, 0);
    secs(&mut game, 2);
    buzz(&mut game, A);
    judge(&mut game, false);
    assert_eq!(total(&game), Some(30_000));
    secs(&mut game, 29);
    buzz(&mut game, B);
    judge(&mut game, false);
    assert_eq!(total(&game), Some(10_000));
}

#[test]
fn timer_waits_for_the_clip() {
    let mut game = started(with_clip());
    choose(&mut game, 0, 0);
    assert!(game.state().media_playing);
    assert!(secs(&mut game, 600).is_empty());
    assert_eq!(total(&game), None);

    // A press stops the clip, a wrong answer resumes it.
    buzz(&mut game, A);
    assert!(!game.state().media_playing);
    assert!(game.media_finished().is_empty());
    judge(&mut game, false);
    assert!(game.state().media_playing);
    assert_eq!(total(&game), None);

    game.media_finished();
    assert!(!game.state().media_playing);
    assert_eq!(total(&game), Some(10_000));
    // Repeated reports do not restart the timer.
    secs(&mut game, 4);
    game.media_finished();
    assert_eq!(game.state().timer.unwrap().remaining_ms, 6_000);
    secs(&mut game, 6);
    assert!(matches!(game.state().phase, Phase::Reveal { .. }));
}

#[test]
fn host_can_stop_the_clip() {
    let mut game = started(with_clip());
    choose(&mut game, 0, 0);
    assert!(game.host_state().actions.contains(&HostCommand::Continue));
    go(&mut game);
    assert!(matches!(game.state().phase, Phase::Buzzing { .. }));
    assert_eq!(total(&game), Some(10_000));
}

#[test]
fn text_beside_a_broken_clip_still_gets_reading_time() {
    let mut pack = with_clip();
    pack.rounds[0].themes[0].questions[0].text = "а".repeat(30);
    let mut game = started(pack.clone());
    choose(&mut game, 0, 0);
    game.media_finished();
    assert_eq!(total(&game), Some(14_000));

    // During a long clip there was enough time to read.
    let mut game = started(pack);
    choose(&mut game, 0, 0);
    secs(&mut game, 20);
    game.media_finished();
    assert_eq!(total(&game), Some(10_000));
}

#[test]
fn clip_for_one_player_and_in_the_final() {
    let mut pack = with_clip();
    pack.rounds[0].themes[0].questions[0].kind = QuestionType::Auction;
    let mut last = pack.rounds[0].themes[0].clone();
    last.questions.truncate(1);
    last.questions[0].kind = QuestionType::Normal;
    pack.final_round.as_mut().unwrap().themes = vec![last];
    let mut game = started(pack.clone());
    choose(&mut game, 0, 0);
    assert!(matches!(
        game.state().phase,
        Phase::Answering { player: A, .. }
    ));
    assert!(game.state().media_playing);
    assert!(game.host_state().actions.contains(&HostCommand::Continue));
    game.media_finished();
    assert_eq!(total(&game), Some(15_000));

    let mut game = at_final(pack, [500, 500, 0]);
    go(&mut game);
    for player in [A, B] {
        game.player(player, PlayerCommand::FinalBet { amount: 1 })
            .unwrap();
    }
    assert!(matches!(game.state().phase, Phase::FinalAnswers { .. }));
    assert_eq!((game.state().media_playing, total(&game)), (true, None));
    game.media_finished();
    assert_eq!(total(&game), Some(30_000));
}

#[test]
fn with_false_starts_buttons_open_by_themselves() {
    let mut pack = with_clip();
    pack.rules.false_starts = true;
    pack.rounds[0].themes[0].questions[1].text = "а".repeat(30);
    let mut game = started(pack);
    choose(&mut game, 0, 0);
    secs(&mut game, 60);
    assert!(matches!(game.state().phase, Phase::Reading { .. }));
    assert_eq!(game.media_finished(), [Event::ButtonsOpened]);
    assert_eq!(total(&game), Some(10_000));
    secs(&mut game, 10);
    go(&mut game);

    choose(&mut game, 0, 1);
    assert_eq!(total(&game), Some(4_000));
    assert_eq!(secs(&mut game, 4), [Event::ButtonsOpened]);
    assert!(matches!(game.state().phase, Phase::Buzzing { .. }));
}
