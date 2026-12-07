//! Joins what the League client knows about the ten players (ranks, Riot IDs)
//! with what the game reports (champions, positions, teams).

use crate::ddragon::ChampionNames;
use crate::lcu::Rank;
use crate::live::AllGameData;

/// One player as the League client describes them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClientPlayer {
    pub puuid: String,
    /// 1 = blue side (ORDER), 2 = red side (CHAOS).
    pub team: u8,
    pub champion_id: i64,
    /// Empty when the client would not reveal the name.
    pub game_name: String,
    pub tag_line: String,
    /// Account (summoner) level; 0 when unknown.
    pub level: u32,
    /// Profile icon id; 0 when unknown.
    pub icon: u32,
    pub rank: Rank,
    /// Champion mastery by champion id (empty if the client gave none).
    pub mastery: std::collections::HashMap<i64, crate::lcu::Mastery>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RankedPlayer {
    /// "ORDER" or "CHAOS".
    pub team: String,
    /// Full Riot ID ("Name#TAG"), or empty if unknown.
    pub riot_id: String,
    pub is_me: bool,
    pub name: String,
    pub champion: String,
    pub position: String,
    pub rank: Rank,
    /// Mastery of the champion being played, when known.
    pub mastery: Option<crate::lcu::Mastery>,
    /// Account (summoner) level; 0 when unknown.
    pub level: u32,
    /// Profile icon id; 0 when unknown.
    pub icon: u32,
}

fn team_name(team: u8) -> &'static str {
    if team == 2 {
        "CHAOS"
    } else {
        "ORDER"
    }
}

/// Build the rank table.
///
/// With `live` data (in game) the rows follow the game's own player list, so
/// champions, positions and order are exact, and ranks are attached by Riot
/// game name. Without it (loading screen) the rows come from the client's
/// list, with champion names looked up by id where `champions` is available.
pub fn join(
    client: &[ClientPlayer],
    live: Option<&AllGameData>,
    champions: &ChampionNames,
    my_puuid: &str,
) -> Vec<RankedPlayer> {
    match live.filter(|d| !d.all_players.is_empty()) {
        Some(data) => {
            let me = data.active_player.names();
            data.all_players
                .iter()
                .map(|p| {
                    let names = p.names();
                    let found = client.iter().find(|c| {
                        let full = format!("{}#{}", c.game_name, c.tag_line);
                        names.matches(&c.game_name) || names.matches(&full)
                    });
                    let riot_id = if p.riot_id.contains('#') {
                        p.riot_id.clone()
                    } else if !p.riot_id_game_name.is_empty() && !p.riot_id_tag_line.is_empty() {
                        format!("{}#{}", p.riot_id_game_name, p.riot_id_tag_line)
                    } else {
                        found.filter(|c| !c.tag_line.is_empty()).map(|c| format!("{}#{}", c.game_name, c.tag_line)).unwrap_or_default()
                    };
                    RankedPlayer {
                        team: p.team.clone(),
                        riot_id,
                        is_me: [&p.riot_id_game_name, &p.summoner_name, &p.riot_id].into_iter().any(|n| me.matches(n)),
                        name: p.display_name().to_string(),
                        champion: p.champion_name.clone(),
                        position: p.position.clone(),
                        rank: found.map(|c| c.rank.clone()).unwrap_or_default(),
                        mastery: found.and_then(|c| champions.id_for_name(&p.champion_name).and_then(|id| c.mastery.get(&id).copied())),
                        level: found.map_or(0, |c| c.level),
                        icon: found.map_or(0, |c| c.icon),
                    }
                })
                .collect()
        }
        None => client
            .iter()
            .map(|c| RankedPlayer {
                team: team_name(c.team).to_string(),
                riot_id: if c.game_name.is_empty() || c.tag_line.is_empty() { String::new() } else { format!("{}#{}", c.game_name, c.tag_line) },
                is_me: !my_puuid.is_empty() && c.puuid == my_puuid,
                name: c.game_name.clone(),
                champion: champions.get(c.champion_id).unwrap_or("").to_string(),
                position: String::new(),
                rank: c.rank.clone(),
                mastery: c.mastery.get(&c.champion_id).copied(),
                level: c.level,
                icon: c.icon,
            })
            .collect(),
    }
}

/// The local player's team in a rank table, defaulting to blue side.
pub fn my_team(rows: &[RankedPlayer]) -> &str {
    rows.iter().find(|r| r.is_me).map(|r| r.team.as_str()).unwrap_or("ORDER")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank(tier: &str, div: &str, lp: i64) -> Rank {
        Rank { tier: tier.into(), division: div.into(), lp, wins: 10, losses: 10 }
    }

    fn client() -> Vec<ClientPlayer> {
        vec![
            ClientPlayer {
                puuid: "me".into(), team: 1, champion_id: 103, game_name: "mid me".into(), tag_line: "EUW".into(), rank: rank("GOLD", "II", 45), level: 312, icon: 4568,
                mastery: [(103, crate::lcu::Mastery { level: 7, points: 245_000 }), (238, crate::lcu::Mastery { level: 1, points: 900 })].into_iter().collect(),
            },
            ClientPlayer { puuid: "foe".into(), team: 2, champion_id: 238, game_name: "MidFoe".into(), tag_line: "KR1".into(), rank: rank("PLATINUM", "IV", 3), ..Default::default() },
            ClientPlayer { puuid: "hidden".into(), team: 2, champion_id: 999, ..Default::default() },
        ]
    }

    #[test]
    fn loading_screen_uses_client_list() {
        let champs = ChampionNames::from_json(r#"{"data":{"Ahri":{"key":"103","name":"Ahri"},"Zed":{"key":"238","name":"Zed"}}}"#).unwrap();
        let rows = join(&client(), None, &champs, "me");
        assert_eq!(rows.len(), 3);
        assert_eq!((rows[0].team.as_str(), rows[0].is_me, rows[0].champion.as_str()), ("ORDER", true, "Ahri"));
        assert_eq!((rows[1].team.as_str(), rows[1].is_me, rows[1].champion.as_str()), ("CHAOS", false, "Zed"));
        assert_eq!(rows[1].rank.label(), "Platinum IV 3 LP");
        assert_eq!(rows[1].riot_id, "MidFoe#KR1");
        assert_eq!(rows[2].riot_id, ""); // hidden player
        assert_eq!(rows[0].mastery.map(|m| m.points), Some(245_000), "mastery of the champion played");
        assert_eq!(rows[1].mastery, None, "none known");
        assert_eq!((rows[2].name.as_str(), rows[2].champion.as_str()), ("", "")); // hidden player, unknown champion
        assert_eq!(my_team(&rows), "ORDER");
        // Without knowing who I am nobody is flagged.
        assert!(join(&client(), None, &champs, "").iter().all(|r| !r.is_me));
    }

    #[test]
    fn in_game_follows_live_list_and_attaches_ranks_by_name() {
        let live = AllGameData::parse(include_str!("../tests/fixtures/allgamedata_sample.json")).unwrap();
        let rows = join(&client(), Some(&live), &ChampionNames::default(), "");
        assert_eq!(rows.len(), 10);
        let me = rows.iter().find(|r| r.is_me).unwrap();
        assert_eq!((me.champion.as_str(), me.position.as_str()), ("Ahri", "MIDDLE"));
        assert_eq!(me.rank.label(), "Gold II 45 LP"); // matched despite different letter case
        assert_eq!(me.riot_id, "Mid Me#EUW");
        let zed = rows.iter().find(|r| r.champion == "Zed").unwrap();
        assert_eq!(zed.rank.tier, "PLATINUM");
        let garen = rows.iter().find(|r| r.champion == "Garen").unwrap();
        assert!(!garen.rank.is_ranked()); // the client had nothing for this player
        assert_eq!(my_team(&rows), "ORDER");
    }

    #[test]
    fn empty_live_data_falls_back_to_client_list() {
        let rows = join(&client(), Some(&AllGameData::default()), &ChampionNames::default(), "me");
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn account_levels_come_along() {
        let rows = join(&client(), None, &ChampionNames::default(), "me");
        assert_eq!(rows.iter().map(|r| r.level).collect::<Vec<_>>(), [312, 0, 0]);
        assert_eq!(rows[0].icon, 4568);
        let v = serde_json::json!({ "gameName": "X", "tagLine": "EUW", "summonerLevel": 87, "profileIconId": 29 });
        assert_eq!(crate::lcu::summoner_level(&v), 87);
        assert_eq!(crate::lcu::profile_icon(&v), 29);
        assert_eq!(crate::lcu::summoner_level(&serde_json::json!({})), 0);
    }
}