//! Kanban board: reads and updates tasks through the Hermes Kanban plugin API
//! (`/api/plugins/kanban/`).

use std::rc::Rc;

use chrono::{DateTime, Local};
use serde_json::{Value, json};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{
    app::Shared,
    client::{Command, encode},
    gateway::Conn,
    ui::{AppWindow, KanbanCard, KanbanColumn, KanbanComment},
};

const BASE: &str = "/api/plugins/kanban";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Column {
    pub name: String,
    pub label: String,
    pub count: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub id: String,
    pub title: String,
    pub body: String,
    pub status: String,
    pub status_label: String,
    pub assignee: String,
    pub initial: String,
    pub priority: i32,
    pub summary: String,
    pub comments: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Comment {
    pub author: String,
    pub initial: String,
    pub body: String,
    pub created: String,
}

#[derive(Clone, Debug, Default)]
pub struct Board {
    pub columns: Vec<Column>,
    pub cards: Vec<Card>,
}

/// One board on the server, as listed by `/boards`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoardEntry {
    pub slug: String,
    pub name: String,
    pub total: i32,
    pub current: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Detail {
    pub card: Card,
    pub comments: Vec<Comment>,
}

pub enum Work {
    Load { board: String, archive: bool },
    Boards,
    CreateBoard { slug: String, name: String },
    Open { id: String, board: String },
    Create { title: String, body: String, assignee: String, priority: i32, board: String },
    Move { id: String, status: String, board: String },
    Delete { id: String, board: String },
    Comment { id: String, body: String, board: String },
}

pub enum Outcome {
    Board(Board),
    Boards(Vec<BoardEntry>),
    Created(String),
    Detail(Detail),
    Refresh,
    Deleted,
}

pub fn column_label(name: &str) -> String {
    match name {
        "triage" => "Triage".into(),
        "todo" => "Todo".into(),
        "ready" => "Ready".into(),
        "in_progress" => "In Progress".into(),
        "review" => "Review".into(),
        "blocked" => "Blocked".into(),
        "done" => "Done".into(),
        "archived" => "Archived".into(),
        other => other
            .split('_')
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut chars = w.chars();
                match chars.next() {
                    Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn format_time(val: &Value) -> String {
    if let Some(ts) = val.as_i64() {
        return DateTime::from_timestamp(ts, 0)
            .map(|dt| dt.with_timezone(&Local).format("%-d %b %H:%M").to_string())
            .unwrap_or_default();
    }
    if let Some(s) = val.as_str() {
        if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
            return dt.with_timezone(&Local).format("%-d %b %H:%M").to_string();
        }
        return s.to_string();
    }
    String::new()
}

fn initial(name: &str) -> String {
    name.trim().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
}

fn parse_card(v: &Value, fallback_status: &str) -> Card {
    let status = v["status"].as_str().unwrap_or(fallback_status).to_string();
    let assignee = v["assignee"].as_str().unwrap_or_default().to_string();
    Card {
        id: v["id"].as_str().unwrap_or_default().to_string(),
        title: v["title"].as_str().unwrap_or("Untitled").to_string(),
        body: v["body"].as_str().unwrap_or_default().to_string(),
        status_label: column_label(&status),
        status,
        initial: initial(&assignee),
        assignee,
        priority: v["priority"].as_i64().unwrap_or(0) as i32,
        summary: v["latest_summary"].as_str().unwrap_or_default().to_string(),
        comments: v["comment_count"].as_i64().unwrap_or(0) as i32,
    }
}

pub fn parse_board(value: &Value) -> Board {
    let mut columns = Vec::new();
    let mut cards = Vec::new();
    for col in value["columns"].as_array().into_iter().flatten() {
        let name = col["name"].as_str().unwrap_or_default().to_string();
        let tasks = col["tasks"].as_array().cloned().unwrap_or_default();
        columns.push(Column { name: name.clone(), label: column_label(&name), count: tasks.len() });
        for task in tasks {
            cards.push(parse_card(&task, &name));
        }
    }
    Board { columns, cards }
}

pub fn parse_boards(value: &Value) -> Vec<BoardEntry> {
    let server_current = value["current"].as_str().unwrap_or_default();
    value["boards"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|b| {
            let slug = b["slug"].as_str().unwrap_or_default().to_string();
            BoardEntry {
                name: b["name"]
                    .as_str()
                    .filter(|n| !n.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| column_label(&slug)),
                current: b["is_current"].as_bool().unwrap_or(slug == server_current),
                total: b["total"].as_i64().unwrap_or(0) as i32,
                slug,
            }
        })
        .collect()
}

/// `?board=<slug>` for the board the app has picked, empty for the server's own.
fn board_and(board: &str, extra: &str) -> String {
    match (board.is_empty(), extra.is_empty()) {
        (true, true) => String::new(),
        (true, false) => format!("?{extra}"),
        (false, true) => format!("?board={}", encode(board)),
        (false, false) => format!("?board={}&{extra}", encode(board)),
    }
}

pub fn parse_detail(value: &Value) -> Detail {
    let card = parse_card(&value["task"], "todo");
    let comments = value["comments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            let author = c["author"].as_str().unwrap_or("unknown").to_string();
            Comment {
                initial: initial(&author),
                author,
                body: c["body"].as_str().unwrap_or_default().to_string(),
                created: format_time(&c["created_at"]),
            }
        })
        .collect();
    Detail { card, comments }
}

pub async fn run(conn: &Conn, work: Work) -> Result<Outcome, String> {
    match work {
        Work::Load { board, archive } => {
            let extra = if archive { "include_archived=true" } else { "" };
            let value = conn.get_json(&format!("{BASE}/board{}", board_and(&board, extra))).await?;
            Ok(Outcome::Board(parse_board(&value)))
        }
        Work::Boards => {
            let value = conn.get_json(&format!("{BASE}/boards")).await?;
            Ok(Outcome::Boards(parse_boards(&value)))
        }
        Work::CreateBoard { slug, name } => {
            let mut payload = json!({ "slug": slug });
            if !name.trim().is_empty() {
                payload["name"] = json!(name.trim());
            }
            conn.post_json(&format!("{BASE}/boards"), &payload).await?;
            Ok(Outcome::Created(slug))
        }
        Work::Open { id, board } => {
            let value =
                conn.get_json(&format!("{BASE}/tasks/{}{}", encode(&id), board_and(&board, ""))).await?;
            Ok(Outcome::Detail(parse_detail(&value)))
        }
        Work::Create { title, body, assignee, priority, board } => {
            let mut payload = json!({ "title": title, "priority": priority });
            if !body.trim().is_empty() {
                payload["body"] = json!(body);
            }
            if !assignee.trim().is_empty() {
                payload["assignee"] = json!(assignee.trim());
            }
            conn.post_json(&format!("{BASE}/tasks{}", board_and(&board, "")), &payload).await?;
            Ok(Outcome::Refresh)
        }
        Work::Move { id, status, board } => {
            conn.patch_json(
                &format!("{BASE}/tasks/{}{}", encode(&id), board_and(&board, "")),
                &json!({ "status": status }),
            )
            .await?;
            Ok(Outcome::Refresh)
        }
        Work::Delete { id, board } => {
            conn.delete_json(&format!("{BASE}/tasks/{}{}", encode(&id), board_and(&board, ""))).await?;
            Ok(Outcome::Deleted)
        }
        Work::Comment { id, body, board } => {
            conn.post_json(
                &format!("{BASE}/tasks/{}/comments{}", encode(&id), board_and(&board, "")),
                &json!({ "body": body }),
            )
            .await?;
            let value =
                conn.get_json(&format!("{BASE}/tasks/{}{}", encode(&id), board_and(&board, ""))).await?;
            Ok(Outcome::Detail(parse_detail(&value)))
        }
    }
}

fn send(window: &AppWindow, state: &Shared, work: Work) {
    window.set_kanban_busy(true);
    window.set_kanban_error("".into());
    let weak = window.as_weak();
    let tx = state.borrow().commands.clone();
    let done: Box<dyn FnOnce(Result<Outcome, String>) + Send> = Box::new(move |result| {
        let _ = slint::invoke_from_event_loop(move || {
            let Some(window) = weak.upgrade() else { return };
            window.set_kanban_busy(false);
            match result {
                Ok(Outcome::Board(board)) => paint_board(&window, &board),
                Ok(Outcome::Boards(list)) => paint_boards(&window, &list),
                Ok(Outcome::Created(slug)) => {
                    window.set_kanban_board(slug.into());
                    window.set_kanban_archive(false);
                    window.invoke_kanban_refresh();
                }
                Ok(Outcome::Detail(detail)) => paint_detail(&window, &detail),
                Ok(Outcome::Refresh) => {
                    let detail_id = window.get_kanban_detail_id();
                    window.invoke_kanban_refresh();
                    if !detail_id.is_empty() {
                        window.invoke_kanban_open_task(detail_id);
                    }
                }
                Ok(Outcome::Deleted) => {
                    window.set_kanban_detail_id("".into());
                    window.set_kanban_comments(ModelRc::from(Rc::new(VecModel::default())));
                    window.invoke_kanban_refresh();
                }
                Err(error) => window.set_kanban_error(error.into()),
            }
        });
    });
    if let Some(tx) = tx {
        let _ = tx.send(Command::Kanban(work, done));
    } else {
        window.set_kanban_busy(false);
        window.set_kanban_error("Offline".into());
    }
}

fn paint_board(window: &AppWindow, board: &Board) {
    let cols: Vec<KanbanColumn> = board
        .columns
        .iter()
        .map(|c| KanbanColumn {
            name: c.name.as_str().into(),
            label: c.label.as_str().into(),
            count: c.count as i32,
        })
        .collect();
    // Cards come grouped by column already, so a card is the first of its column
    // when no earlier card shares its status.
    let mut seen: Vec<&str> = Vec::new();
    let mut cards: Vec<KanbanCard> = Vec::with_capacity(board.cards.len());
    for c in &board.cards {
        let first = !seen.contains(&c.status.as_str());
        if first {
            seen.push(c.status.as_str());
        }
        let column = board.columns.iter().find(|col| col.name == c.status);
        cards.push(KanbanCard {
            id: c.id.as_str().into(),
            title: c.title.as_str().into(),
            body: c.body.as_str().into(),
            status: c.status.as_str().into(),
            status_label: c.status_label.as_str().into(),
            assignee: c.assignee.as_str().into(),
            initial: c.initial.as_str().into(),
            priority: c.priority,
            summary: c.summary.as_str().into(),
            comments: c.comments,
            first,
            column: column.map(|col| col.label.as_str()).unwrap_or(c.status.as_str()).into(),
            column_total: column.map(|col| col.count as i32).unwrap_or(0),
        });
    }
    let archived = cards.iter().filter(|c| c.status == "archived").count() as i32;
    window.set_kanban_archived(archived);
    window.set_kanban_columns(Rc::new(VecModel::from(cols)).into());
    window.set_kanban_cards(Rc::new(VecModel::from(cards)).into());
}

fn paint_boards(window: &AppWindow, list: &[BoardEntry]) {
    let mut active = window.get_kanban_board().to_string();
    if active.is_empty() || !list.iter().any(|b| b.slug == active) {
        active = list
            .iter()
            .find(|b| b.current)
            .or_else(|| list.first())
            .map(|b| b.slug.clone())
            .unwrap_or_default();
        window.set_kanban_board(active.as_str().into());
    }
    let name =
        list.iter().find(|b| b.slug == active).map(|b| b.name.clone()).unwrap_or_else(|| "Board".into());
    window.set_kanban_board_name(name.into());
    let rows: Vec<crate::ui::KanbanBoard> = list
        .iter()
        .map(|b| crate::ui::KanbanBoard {
            slug: b.slug.as_str().into(),
            name: b.name.as_str().into(),
            total: b.total,
            current: b.slug == active,
        })
        .collect();
    window.set_kanban_boards(Rc::new(VecModel::from(rows)).into());
}

fn paint_detail(window: &AppWindow, detail: &Detail) {
    let c = &detail.card;
    window.set_kanban_detail_id(c.id.as_str().into());
    window.set_kanban_detail_title(c.title.as_str().into());
    window.set_kanban_detail_body(c.body.as_str().into());
    window.set_kanban_detail_status(c.status.as_str().into());
    window.set_kanban_detail_assignee(c.assignee.as_str().into());
    window.set_kanban_detail_initial(c.initial.as_str().into());
    window.set_kanban_detail_status_label(c.status_label.as_str().into());
    window.set_kanban_detail_priority(c.priority);
    let comments: Vec<KanbanComment> = detail
        .comments
        .iter()
        .map(|m| KanbanComment {
            author: m.author.as_str().into(),
            initial: m.initial.as_str().into(),
            body: m.body.as_str().into(),
            created: m.created.as_str().into(),
        })
        .collect();
    window.set_kanban_comments(Rc::new(VecModel::from(comments)).into());
}

pub fn wire(window: &AppWindow, state: &Shared) {
    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_kanban_refresh(move || {
        let window = weak.unwrap();
        send(&window, &shared, Work::Boards);
        let board = window.get_kanban_board().to_string();
        let archive = window.get_kanban_archive();
        send(&window, &shared, Work::Load { board, archive });
    });

    let weak = window.as_weak();
    window.on_kanban_pick_board(move |slug| {
        let window = weak.unwrap();
        window.set_kanban_board(slug);
        window.invoke_kanban_refresh();
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_kanban_create_board(move |slug, name| {
        let slug = slug.trim().to_string();
        if slug.is_empty() {
            return;
        }
        let window = weak.unwrap();
        window.set_kanban_new_board(false);
        send(&window, &shared, Work::CreateBoard { slug, name: name.into() });
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_kanban_open_task(move |id| {
        let window = weak.unwrap();
        let board = window.get_kanban_board().to_string();
        send(&window, &shared, Work::Open { id: id.into(), board });
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_kanban_create(move |title, body, assignee, priority| {
        let title = title.trim().to_string();
        if title.is_empty() {
            return;
        }
        let window = weak.unwrap();
        let board = window.get_kanban_board().to_string();
        window.set_kanban_new(false);
        send(
            &window,
            &shared,
            Work::Create { title, body: body.into(), assignee: assignee.into(), priority, board },
        );
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_kanban_move(move |id, status| {
        let window = weak.unwrap();
        let board = window.get_kanban_board().to_string();
        send(&window, &shared, Work::Move { id: id.into(), status: status.into(), board });
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_kanban_delete(move |id| {
        let window = weak.unwrap();
        let board = window.get_kanban_board().to_string();
        send(&window, &shared, Work::Delete { id: id.into(), board });
    });

    let (weak, shared) = (window.as_weak(), state.clone());
    window.on_kanban_comment(move |id, body| {
        let body = body.trim().to_string();
        if body.is_empty() {
            return;
        }
        let window = weak.unwrap();
        let board = window.get_kanban_board().to_string();
        send(&window, &shared, Work::Comment { id: id.into(), body, board });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_parses_columns_and_cards() {
        let raw = json!({
            "columns": [
                {
                    "name": "todo",
                    "tasks": [
                        {
                            "id": "t1",
                            "title": "Fix mobile selection",
                            "body": "Add teardrop handles",
                            "status": "todo",
                            "assignee": "rin",
                            "priority": 2,
                            "latest_summary": "Needs handles",
                            "comment_count": 3
                        }
                    ]
                },
                {
                    "name": "in_progress",
                    "tasks": []
                }
            ]
        });
        let board = parse_board(&raw);
        assert_eq!(board.columns.len(), 2);
        assert_eq!(board.columns[0].label, "Todo");
        assert_eq!(board.columns[0].count, 1);
        assert_eq!(board.columns[1].label, "In Progress");
        assert_eq!(board.cards.len(), 1);
        assert_eq!(board.cards[0].assignee, "rin");
        assert_eq!(board.cards[0].comments, 3);
    }

    #[test]
    fn boards_parse_names_and_the_active_one() {
        let raw = json!({
            "current": "default",
            "boards": [
                {"slug": "default", "name": "", "total": 3, "is_current": true},
                {"slug": "tugas-rumah", "name": "Tugas Rumah", "total": 0}
            ]
        });
        let boards = parse_boards(&raw);
        assert_eq!(boards.len(), 2);
        assert_eq!(boards[0].name, "Default");
        assert!(boards[0].current);
        assert_eq!(boards[1].name, "Tugas Rumah");
        assert!(!boards[1].current);
        assert_eq!(boards[0].total, 3);
    }

    #[test]
    fn board_query_follows_the_picked_board() {
        assert_eq!(board_and("", ""), "");
        assert_eq!(board_and("", "include_archived=true"), "?include_archived=true");
        assert_eq!(board_and("default", ""), "?board=default");
        assert_eq!(
            board_and("tugas-rumah", "include_archived=true"),
            "?board=tugas-rumah&include_archived=true"
        );
    }

    #[test]
    fn detail_parses_task_and_comments() {
        let raw = json!({
            "task": {
                "id": "t2",
                "title": "Ship Kanban",
                "body": "Wire API",
                "status": "review",
                "assignee": "megumii",
                "priority": 1
            },
            "comments": [
                {
                    "author": "rin",
                    "body": "Looks great!",
                    "created_at": 1735660000
                }
            ]
        });
        let detail = parse_detail(&raw);
        assert_eq!(detail.card.status_label, "Review");
        assert_eq!(detail.comments.len(), 1);
        assert_eq!(detail.comments[0].author, "rin");
        assert_eq!(detail.comments[0].body, "Looks great!");
    }
}
