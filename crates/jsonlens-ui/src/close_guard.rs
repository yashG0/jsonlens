/// User choice in the unsaved-changes confirmation dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseChoice {
    Cancel,
    Discard,
    Save,
}

impl CloseChoice {
    /// Maps an `AdwAlertDialog` response ID to a typed choice.
    /// Any unknown or dismissed/Escape response safely resolves to `Cancel`.
    pub fn from_response(response: &str) -> Self {
        match response {
            "discard" => Self::Discard,
            "save" => Self::Save,
            _ => Self::Cancel,
        }
    }
}

/// Snapshot of a tab's close-guard state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabCloseEntry<Id> {
    pub id: Id,
    pub is_modified: bool,
}

/// Next action for closing one or more tabs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptStep<Id> {
    Ask(Id),
    Complete { to_save: Vec<Id> },
    Abort,
}

/// Pure state machine for multi-tab close confirmation.
///
/// Guarantees:
/// - Unmodified tabs are never prompted.
/// - Every modified tab is decided before any tab is saved or discarded.
/// - Choosing `Cancel` at any point aborts the entire close with no discards.
#[derive(Debug, Clone)]
pub struct ClosePlan<Id: Copy + Eq> {
    pending: Vec<Id>,
    to_save: Vec<Id>,
    aborted: bool,
}

impl<Id: Copy + Eq> ClosePlan<Id> {
    pub fn new(entries: impl IntoIterator<Item = TabCloseEntry<Id>>) -> Self {
        let pending = entries
            .into_iter()
            .filter(|entry| entry.is_modified)
            .map(|entry| entry.id)
            .collect();
        Self {
            pending,
            to_save: Vec::new(),
            aborted: false,
        }
    }

    pub fn next_step(&self) -> PromptStep<Id> {
        if self.aborted {
            PromptStep::Abort
        } else if let Some(&id) = self.pending.first() {
            PromptStep::Ask(id)
        } else {
            PromptStep::Complete {
                to_save: self.to_save.clone(),
            }
        }
    }

    pub fn record(&mut self, choice: CloseChoice) -> PromptStep<Id> {
        if self.aborted {
            return PromptStep::Abort;
        }
        match choice {
            CloseChoice::Cancel => {
                self.aborted = true;
                self.pending.clear();
                self.to_save.clear();
                PromptStep::Abort
            }
            CloseChoice::Discard => {
                if !self.pending.is_empty() {
                    self.pending.remove(0);
                }
                self.next_step()
            }
            CloseChoice::Save => {
                if !self.pending.is_empty() {
                    let id = self.pending.remove(0);
                    self.to_save.push(id);
                }
                self.next_step()
            }
        }
    }
}

/// Returns `true` only if no edits happened while an async save was in flight.
pub fn should_mark_clean_after_save(saved_revision: u64, current_revision: u64) -> bool {
    saved_revision == current_revision
}

/// Returns `true` when reloading from disk would overwrite unsaved edits.
pub fn reload_needs_confirmation(is_modified: bool) -> bool {
    is_modified
}

/// Returns `true` only when every requested save succeeded.
#[allow(dead_code)]
pub fn can_proceed_after_saves(save_outcomes: impl IntoIterator<Item = bool>) -> bool {
    save_outcomes.into_iter().all(|ok| ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmodified_tabs_complete_without_prompt() {
        let plan = ClosePlan::new([
            TabCloseEntry {
                id: 0,
                is_modified: false,
            },
            TabCloseEntry {
                id: 1,
                is_modified: false,
            },
        ]);
        assert_eq!(plan.next_step(), PromptStep::Complete { to_save: vec![] });
    }

    #[test]
    fn cancel_on_second_modified_tab_aborts_whole_close() {
        let mut plan = ClosePlan::new([
            TabCloseEntry {
                id: 10,
                is_modified: true,
            },
            TabCloseEntry {
                id: 20,
                is_modified: false,
            },
            TabCloseEntry {
                id: 30,
                is_modified: true,
            },
        ]);

        assert_eq!(plan.next_step(), PromptStep::Ask(10));
        // Even after choosing Save or Discard on tab 10, nothing is executed yet.
        assert_eq!(plan.record(CloseChoice::Save), PromptStep::Ask(30));
        assert_eq!(plan.record(CloseChoice::Cancel), PromptStep::Abort);
        // Subsequent calls remain aborted.
        assert_eq!(plan.next_step(), PromptStep::Abort);
        assert_eq!(plan.record(CloseChoice::Discard), PromptStep::Abort);
    }

    #[test]
    fn collects_only_saved_tabs_after_all_decisions() {
        let mut plan = ClosePlan::new([
            TabCloseEntry {
                id: 1,
                is_modified: true,
            },
            TabCloseEntry {
                id: 2,
                is_modified: true,
            },
            TabCloseEntry {
                id: 3,
                is_modified: true,
            },
        ]);

        assert_eq!(plan.next_step(), PromptStep::Ask(1));
        assert_eq!(plan.record(CloseChoice::Discard), PromptStep::Ask(2));
        assert_eq!(plan.record(CloseChoice::Save), PromptStep::Ask(3));
        assert_eq!(
            plan.record(CloseChoice::Save),
            PromptStep::Complete {
                to_save: vec![2, 3]
            }
        );
    }

    #[test]
    fn unknown_and_escape_responses_map_to_cancel() {
        assert_eq!(CloseChoice::from_response("cancel"), CloseChoice::Cancel);
        assert_eq!(CloseChoice::from_response(""), CloseChoice::Cancel);
        assert_eq!(CloseChoice::from_response("escape"), CloseChoice::Cancel);
        assert_eq!(CloseChoice::from_response("discard"), CloseChoice::Discard);
        assert_eq!(CloseChoice::from_response("save"), CloseChoice::Save);
    }

    #[test]
    fn edit_during_async_save_keeps_tab_modified() {
        assert!(should_mark_clean_after_save(5, 5));
        assert!(!should_mark_clean_after_save(5, 6));
        assert!(!should_mark_clean_after_save(6, 5));
    }

    #[test]
    fn failed_or_cancelled_save_blocks_close() {
        assert!(can_proceed_after_saves([]));
        assert!(can_proceed_after_saves([true, true]));
        assert!(!can_proceed_after_saves([true, false]));
        assert!(!can_proceed_after_saves([false, true]));
    }

    #[test]
    fn reload_confirms_only_when_modified() {
        assert!(!reload_needs_confirmation(false));
        assert!(reload_needs_confirmation(true));
    }
}
