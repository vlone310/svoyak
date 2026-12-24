use serde::{Deserialize, Serialize};

/// Правила партии. Любое поле можно задать в паке, остальные берутся по умолчанию.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    pub timers: Timers,
    /// Снимать очки за неверный ответ.
    pub wrong_answer_penalty: bool,
    /// Запоминать нажатия, пока отвечает другой игрок: после неверного ответа
    /// слово сразу получает следующий в очереди. В телеигре кнопку жмут заново.
    pub queue_presses: bool,
    /// Разрешить оставить кота в мешке себе.
    pub cat_to_self: bool,
    /// Шаг ставки на аукционе. Если не задан, это наибольший общий делитель цен раунда.
    pub auction_step: Option<i64>,
    /// Кто выбирает первый вопрос во втором и следующих раундах.
    pub round_starter: RoundStarter,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            timers: Timers::default(),
            wrong_answer_penalty: true,
            queue_presses: false,
            cat_to_self: false,
            auction_step: None,
            round_starter: RoundStarter::LowestScore,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundStarter {
    LowestScore,
    LastChooser,
}

/// Таймеры в секундах. `null` отключает таймер: партия ждёт игрока или ведущего.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Timers {
    /// Заставка раунда.
    pub intro: Option<f64>,
    /// Выбор вопроса; по истечении берётся первый самый дешёвый.
    pub choose: Option<f64>,
    /// Чтение вопроса; без таймера кнопки открывает ведущий.
    pub reading: Option<f64>,
    /// Сколько ждать нажатия после открытия кнопок.
    pub buzz: Option<f64>,
    /// Время на ответ. По истечении решение остаётся за ведущим.
    pub answer: Option<f64>,
    /// Показ правильного ответа; без таймера дальше ведёт ведущий.
    pub reveal: Option<f64>,
    /// Передача кота в мешке и выбор его цены.
    pub cat: Option<f64>,
    /// Один ход в торгах.
    pub auction: Option<f64>,
    /// Удаление темы в финале.
    pub final_theme: Option<f64>,
    /// Ставки в финале.
    pub final_bet: Option<f64>,
    /// Ответ в финале.
    pub final_answer: Option<f64>,
    /// Длительность раунда; по истечении раунд кончается после текущего вопроса.
    pub round: Option<f64>,
    /// Блокировка кнопки за фальстарт.
    pub false_start: Option<f64>,
}

impl Default for Timers {
    fn default() -> Self {
        Self {
            intro: Some(5.0),
            choose: Some(30.0),
            reading: None,
            buzz: Some(3.0),
            answer: Some(10.0),
            reveal: None,
            cat: Some(20.0),
            auction: Some(20.0),
            final_theme: Some(20.0),
            final_bet: Some(30.0),
            final_answer: Some(30.0),
            round: None,
            false_start: Some(2.0),
        }
    }
}

impl Timers {
    pub(crate) fn named(&self) -> [(&'static str, Option<f64>); 13] {
        [
            ("intro", self.intro),
            ("choose", self.choose),
            ("reading", self.reading),
            ("buzz", self.buzz),
            ("answer", self.answer),
            ("reveal", self.reveal),
            ("cat", self.cat),
            ("auction", self.auction),
            ("final_theme", self.final_theme),
            ("final_bet", self.final_bet),
            ("final_answer", self.final_answer),
            ("round", self.round),
            ("false_start", self.false_start),
        ]
    }
}
