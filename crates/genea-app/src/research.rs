// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Moduł badawczy: tropy, pytania, dziennik poszukiwań, lista do przejrzenia, komentarze.

use uuid::Uuid;

use crate::{err, AppState, Res};

use genea_core::research::{CommentRecord, LeadRecord, LeadView, LogRecord, QuestionRecord, ReviewRecord, ReviewView};

#[tauri::command]
pub fn list_leads(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<LeadRecord>> {
    state.db.lock().map_err(err)?.list_leads(person_id).map_err(err)
}
#[tauri::command]
pub fn list_tree_leads(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<LeadView>> {
    state.db.lock().map_err(err)?.list_tree_leads(tree_id).map_err(err)
}
#[tauri::command]
pub fn save_lead(state: tauri::State<AppState>, lead: LeadRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_lead(&lead).map_err(err)
}
#[tauri::command]
pub fn delete_lead(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_lead(id).map_err(err)
}
#[tauri::command]
pub fn list_questions(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<QuestionRecord>> {
    state.db.lock().map_err(err)?.list_questions(person_id).map_err(err)
}
#[tauri::command]
pub fn save_question(state: tauri::State<AppState>, question: QuestionRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_question(&question).map_err(err)
}
#[tauri::command]
pub fn delete_question(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_question(id).map_err(err)
}
#[tauri::command]
pub fn list_log(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<LogRecord>> {
    state.db.lock().map_err(err)?.list_log(person_id).map_err(err)
}
#[tauri::command]
pub fn save_log(state: tauri::State<AppState>, entry: LogRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_log(&entry).map_err(err)
}
#[tauri::command]
pub fn delete_log(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_log(id).map_err(err)
}
#[tauri::command]
pub fn list_review(state: tauri::State<AppState>, tree_id: Uuid) -> Res<Vec<ReviewView>> {
    state.db.lock().map_err(err)?.list_review(tree_id).map_err(err)
}
#[tauri::command]
pub fn save_review(state: tauri::State<AppState>, item: ReviewRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_review(&item).map_err(err)
}
#[tauri::command]
pub fn delete_review(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_review(id).map_err(err)
}
/// Zasila listę do przejrzenia z kontroli danych (tylko nowe pozycje). Zwraca liczbę dodanych.
#[tauri::command]
pub fn seed_review(state: tauri::State<AppState>, tree_id: Uuid) -> Res<usize> {
    state.db.lock().map_err(err)?.seed_review_from_check(tree_id).map_err(err)
}
#[tauri::command]
pub fn list_comments(state: tauri::State<AppState>, person_id: Uuid) -> Res<Vec<CommentRecord>> {
    state.db.lock().map_err(err)?.list_comments(person_id).map_err(err)
}
#[tauri::command]
pub fn save_comment(state: tauri::State<AppState>, comment: CommentRecord) -> Res<()> {
    state.db.lock().map_err(err)?.save_comment(&comment).map_err(err)
}
#[tauri::command]
pub fn delete_comment(state: tauri::State<AppState>, id: Uuid) -> Res<()> {
    state.db.lock().map_err(err)?.delete_comment(id).map_err(err)
}
