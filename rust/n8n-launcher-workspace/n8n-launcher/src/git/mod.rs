//! Git module: workflow synchronization.
//! Port de `src/n8n_launcher/git/`.

pub mod manager;

pub use manager::{
    EXCLUDE_BODY, GIT_LOCK_FILENAME, GitProbeStatus, LAUNCHER_GIT_EMAIL, LAUNCHER_GIT_NAME,
    WORKSPACE_BRANCH, workspace_branch, workspace_git_lock,
};

pub use manager::GitError;
/// Re-export commonly used git functions at module level.
pub use manager::{
    ensure_local_excludes, ensure_workspace_branch, git_add, git_add_remote, git_clone, git_commit,
    git_current_branch, git_has_remote, git_has_uncommitted, git_has_unpushed_commits, git_head,
    git_init, git_is_repo, git_list_remote_branches, git_probe_status, git_pull_new_repo, git_push,
    git_push_ref, git_remote_url, git_remove_remote, git_rename_current_branch, git_seed_remote,
    git_set_remote_url, git_ssh_env, remove_local_git_dir, tokenize_remote_url,
};
