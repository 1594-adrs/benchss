//! Plays a few turns with the real Claude Code; it spends the user's quota.

use benchss_arena::{Event, Limits, Match, Seat};
use benchss_harness_players::{ClaudeCodeConfig, ClaudeCodePlayer};
use benchss_rules::RuleSet;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let moves = std::env::args().nth(1).map_or(2, |n| n.parse().unwrap());
    let rules = RuleSet::standard();
    let seat = || {
        let config = ClaudeCodeConfig {
            path: "claude".into(),
            model: Some("haiku".into()),
            effort: Some("low".into()),
        };
        Seat {
            player: Box::new(ClaudeCodePlayer::new(config, rules.clone())),
            limits: Limits::default(),
        }
    };
    let game = Match::new(rules.start(), seat(), seat());
    let (mut events, stopper) = (game.events(), game.stopper());
    let running = tokio::spawn(game.run());
    let mut played = 0;
    while let Ok(event) = events.recv().await {
        println!("{event:?}");
        played += usize::from(matches!(event, Event::Moved { .. }));
        if played == moves {
            stopper.stop();
        }
    }
    running.await.unwrap();
}
