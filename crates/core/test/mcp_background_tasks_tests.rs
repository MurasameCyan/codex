use std::path::PathBuf;

use codex_protocol::protocol::McpTaskStatus;
use pretty_assertions::assert_eq;
use tempfile::tempdir;

use super::*;

#[tokio::test]
async fn registers_backgrounds_tracks_progress_and_completes_mcp_task() {
    let manager = McpBackgroundTaskManager::new();
    let _registered = manager
        .register_running(
            "call-1".to_string(),
            "docs".to_string(),
            "search".to_string(),
            Some(r#"{"q":"codex"}"#.to_string()),
        )
        .await;
    let initial = manager.list_tasks().await;
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].status, McpTaskStatus::Running);
    assert!(!initial[0].is_backgrounded);

    let progressed = manager
        .record_progress("call-1", "50% indexed".to_string(), Some(50.0), Some(100.0))
        .await
        .expect("running task should accept progress");
    assert_eq!(progressed.progress, Some(50.0));
    assert_eq!(progressed.total, Some(100.0));
    assert_eq!(progressed.progress_message.as_deref(), Some("50% indexed"));

    let promoted = manager.background_foreground_tasks().await;
    assert_eq!(promoted.len(), 1);
    assert!(promoted[0].is_backgrounded);

    // Calling background_foreground_tasks again should not re-promote already backgrounded tasks.
    assert!(manager.background_foreground_tasks().await.is_empty());

    let dir = tempdir().expect("tempdir");
    let output_path = write_mcp_task_output(dir.path(), "sess-1", "call-1", "line 1\nline 2\n")
        .await
        .expect("write output file");
    let completed = manager
        .complete_task(
            "call-1",
            McpTaskStatus::Completed,
            Some("line 1\nline 2\n".to_string()),
            /*error*/ None,
            Some(output_path),
        )
        .await
        .expect("complete task");
    assert_eq!(completed.status, McpTaskStatus::Completed);

    let detail = manager
        .read_task("call-1", /*max_bytes*/ 4096)
        .await
        .expect("read task detail");
    assert_eq!(detail.output, "line 1\nline 2\n");
    assert!(!detail.truncated);
}

#[tokio::test]
async fn stop_task_cancels_token_and_marks_killed() {
    let manager = McpBackgroundTaskManager::new();
    let registered = manager
        .register_running(
            "call-stop".to_string(),
            "browser".to_string(),
            "scrape".to_string(),
            /*arguments_preview*/ None,
        )
        .await;
    assert!(!registered.abort_token.is_cancelled());

    let stopped = manager
        .stop_task("call-stop")
        .await
        .expect("running task should stop");
    assert_eq!(stopped.status, McpTaskStatus::Killed);
    assert!(registered.abort_token.is_cancelled());

    // Second stop returns None since it is no longer running.
    assert!(manager.stop_task("call-stop").await.is_none());
}

#[tokio::test]
async fn finish_foreground_call_removes_non_backgrounded_and_completes_raced_backgrounded() {
    let manager = McpBackgroundTaskManager::new();
    let _fg = manager
        .register_running(
            "fg-call".to_string(),
            "srv".to_string(),
            "fast".to_string(),
            /*arguments_preview*/ None,
        )
        .await;
    let fg_snap = manager
        .finish_foreground_call(
            "fg-call",
            McpTaskStatus::Completed,
            Some("ok".to_string()),
            /*error*/ None,
        )
        .await;
    assert!(fg_snap.is_none());
    assert!(manager.list_tasks().await.is_empty());

    let bg = manager
        .register_running(
            "bg-call".to_string(),
            "srv".to_string(),
            "slow".to_string(),
            /*arguments_preview*/ None,
        )
        .await;
    let promoted = manager.background_foreground_tasks().await;
    assert_eq!(promoted.len(), 1);
    assert!(bg.background_token.is_cancelled());

    let raced_snap = manager
        .finish_foreground_call(
            "bg-call",
            McpTaskStatus::Completed,
            Some("done".to_string()),
            /*error*/ None,
        )
        .await
        .expect("backgrounded task should transition to terminal");
    assert_eq!(raced_snap.status, McpTaskStatus::Completed);
    // Second terminal transition returns None to prevent duplicate notifications.
    assert!(
        manager
            .complete_task(
                "bg-call",
                McpTaskStatus::Failed,
                None,
                Some("x".to_string()),
                None
            )
            .await
            .is_none()
    );
}

#[tokio::test]
async fn read_file_tail_truncates_on_line_boundary_and_handles_utf8_and_zero() {
    let dir = tempdir().expect("tempdir");
    let path: PathBuf = dir.path().join("tail.output");
    let content = "alpha line\nbeta line\ngamma line\ndelta line\n";
    tokio::fs::write(&path, content).await.expect("write file");

    let (empty, total_zero, trunc_zero) = read_file_tail(&path, /*max_bytes*/ 0)
        .await
        .expect("read zero");
    assert_eq!(empty, "");
    assert_eq!(total_zero, content.len() as u64);
    assert!(trunc_zero);

    let (tail, total_bytes, truncated) = read_file_tail(&path, /*max_bytes*/ 24)
        .await
        .expect("read tail");
    assert_eq!(total_bytes, content.len() as u64);
    assert!(truncated);
    assert!(tail.ends_with("delta line\n"));
    assert!(!tail.contains("alpha line"));

    // Single-line multibyte UTF-8 truncation must not emit leading replacement char.
    let utf8_path = dir.path().join("utf8.output");
    let utf8_content = "你好世界测试数据".repeat(4);
    tokio::fs::write(&utf8_path, &utf8_content)
        .await
        .expect("write utf8");
    let (utf8_tail, _, utf8_trunc) = read_file_tail(&utf8_path, /*max_bytes*/ 10)
        .await
        .expect("read utf8 tail");
    assert!(utf8_trunc);
    assert!(!utf8_tail.contains('\u{FFFD}'));
    assert!(utf8_content.ends_with(&utf8_tail));
}
