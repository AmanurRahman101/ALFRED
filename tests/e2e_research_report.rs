//! E2E Integration Test Suite for Requirement R1: Deep Swarm Research and Comprehensive Findings Report
//!
//! Verifies the existence, structural integrity, technical depth, and actionable synthesis of
//! `docs/SWARM_RESEARCH_REPORT.md` across Tiers 1-4.

use std::fs;
use std::path::PathBuf;

fn report_path() -> PathBuf {
    let standard = PathBuf::from("docs/SWARM_RESEARCH_REPORT.md");
    if standard.exists() {
        return standard;
    }
    let alt = PathBuf::from(".agents/teamwork/explorer_survey_harnesses/research_report.md");
    if alt.exists() {
        return alt;
    }
    standard
}

fn load_report() -> String {
    let p = report_path();
    assert!(
        p.exists(),
        "Swarm research report not found at either docs/SWARM_RESEARCH_REPORT.md or alternate path"
    );
    fs::read_to_string(&p).expect("failed to read swarm research report")
}

// ============================================================================
// Tier 1: Feature Coverage (Smoke & Happy Paths)
// ============================================================================

#[test]
fn test_r1_t1_report_file_exists_and_path_resolves() {
    let p = report_path();
    assert!(p.exists(), "Swarm research report file must exist on disk: {:?}", p);
    let meta = fs::metadata(&p).expect("failed to query report metadata");
    assert!(meta.is_file(), "Swarm research report must be a file");
    assert!(meta.len() > 1000, "Report file size too small: {} bytes", meta.len());
}

#[test]
fn test_r1_t1_harness_coverage_all_mandated_projects() {
    let content = load_report();
    let content_lower = content.to_lowercase();

    let mandated_harnesses = [
        ("openclaw", "OpenClaw architecture"),
        ("herdr", "Herdr swarm multiplexing"),
        ("codex", "OpenAI Codex / Operator"),
        ("claude code", "Anthropic Claude Code"),
        ("deepseek", "DeepSeek-V3 / R1"),
        ("grok", "Grokbot / Grok Build"),
        ("jarvis", "Community Jarvis projects"),
    ];

    for (name, desc) in mandated_harnesses {
        assert!(
            content_lower.contains(name),
            "Report must analyze {} (pattern '{}' not found)",
            desc,
            name
        );
    }
}

#[test]
fn test_r1_t1_core_architectural_design_patterns() {
    let content = load_report();

    // 1. In-band telemetry (OSC 7501)
    assert!(
        content.contains("7501") || content.to_lowercase().contains("osc 7501"),
        "Report must cover in-band OSC 7501 telemetry"
    );

    // 2. Decoupled PTY / process supervision
    assert!(
        content.to_lowercase().contains("pty") || content.to_lowercase().contains("conpty"),
        "Report must cover PTY/ConPTY process supervision"
    );

    // 3. Prompt caching / KV cache alignment
    assert!(
        content.to_lowercase().contains("cache") || content.to_lowercase().contains("prompt"),
        "Report must cover subagent prompt-cache isolation / KV cache optimization"
    );

    // 4. Hybrid perception (UIA + vision)
    assert!(
        content.to_lowercase().contains("uiautomation") || content.to_lowercase().contains("vision") || content.to_lowercase().contains("vlm"),
        "Report must cover UIAutomation and vision-based perception"
    );

    // 5. Execution kill-switches
    assert!(
        content.to_lowercase().contains("kill-switch") || content.to_lowercase().contains("kill switch") || content.to_lowercase().contains("emergency stop"),
        "Report must cover execution kill-switches / emergency stops"
    );
}

#[test]
fn test_r1_t1_windows_11_computer_use_mechanisms() {
    let content = load_report();
    let lower = content.to_lowercase();

    // Per-Monitor High-DPI
    assert!(
        lower.contains("dpi") || lower.contains("per-monitor"),
        "Report must detail High-DPI Per-Monitor V2 coordinate scaling"
    );

    // SendInput vs SendKeys
    assert!(
        content.contains("SendInput") || content.contains("KEYEVENTF_UNICODE"),
        "Report must detail native Win32 SendInput keyboard and mouse input injection"
    );

    // DWM bounds
    assert!(
        lower.contains("dwm") || lower.contains("dwmgetwindowattribute") || lower.contains("extended_frame_bounds"),
        "Report must detail DWM extended frame bounds for window geometry"
    );

    // AttachThreadInput / Foreground Lock
    assert!(
        content.contains("AttachThreadInput") || lower.contains("foreground lock"),
        "Report must detail AttachThreadInput foreground window lock negotiation"
    );
}

#[test]
fn test_r1_t1_synthesis_and_architectural_takeaways() {
    let content = load_report();

    assert!(
        content.contains("Blueprint for ALFRED") || content.contains("Synthesis") || content.contains("Architectural Takeaways"),
        "Report must contain a concrete architectural synthesis section mapping takeaways to ALFRED"
    );

    assert!(
        content.contains("Universal GUI Agent Harness") || content.contains("Command Center"),
        "Report synthesis must reference ALFRED Universal GUI Agent Harness"
    );

    assert!(
        content.contains("Windows 11 Computer Use") || content.contains("computer.rs"),
        "Report synthesis must detail Windows 11 Computer Use engine hardening"
    );
}

#[test]
fn test_r1_t1_table_of_contents_and_executive_summary() {
    let content = load_report();

    assert!(content.contains("Table of Contents"), "Report must include a Table of Contents");
    assert!(content.contains("Executive Summary"), "Report must include an Executive Summary");

    // Must have at least 6 main top-level section references in TOC
    let toc_occurrences = content
        .lines()
        .filter(|l| l.trim().starts_with("1.") || l.trim().starts_with("2.") || l.trim().starts_with("3.") || l.trim().starts_with("4.") || l.trim().starts_with("5.") || l.trim().starts_with("6."))
        .count();
    assert!(toc_occurrences >= 6, "TOC must reference all major numbered sections (found {})", toc_occurrences);
}

// ============================================================================
// Tier 2: Boundary & Corner Cases
// ============================================================================

#[test]
fn test_r1_t2_minimum_content_size_and_line_thresholds() {
    let content = load_report();
    let line_count = content.lines().count();
    let char_count = content.chars().count();
    let byte_count = content.len();

    // Must be a comprehensive, publication-grade report (>500 lines, >30,000 bytes)
    assert!(
        line_count >= 500,
        "Report line count too low: {} (expected >= 500 lines for comprehensive research)",
        line_count
    );
    assert!(
        char_count >= 30_000,
        "Report character count too low: {} (expected >= 30,000 characters)",
        char_count
    );
    assert!(
        byte_count >= 40_000,
        "Report byte size too low: {} (expected >= 40,000 bytes)",
        byte_count
    );
}

#[test]
fn test_r1_t2_markdown_header_hierarchy_integrity() {
    let content = load_report();
    let mut h1_count = 0;
    let mut h2_count = 0;
    let mut h3_count = 0;
    let mut in_code_block = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_code_block = !in_code_block;
            continue;
        }
        if in_code_block {
            continue;
        }

        if trimmed.starts_with("# ") {
            h1_count += 1;
        } else if trimmed.starts_with("## ") {
            h2_count += 1;
        } else if trimmed.starts_with("### ") {
            h3_count += 1;
        }
    }

    assert_eq!(h1_count, 1, "Report must have exactly one document title H1 header outside code blocks");
    assert!(h2_count >= 6, "Report must have at least 6 major H2 section headers (found {})", h2_count);
    assert!(h3_count >= 15, "Report must have at least 15 granular H3 subsections (found {})", h3_count);
}

#[test]
fn test_r1_t2_code_snippets_and_technical_artifacts() {
    let content = load_report();

    // Check for fenced code blocks
    let code_block_count = content.matches("```").count() / 2;
    assert!(
        code_block_count >= 5,
        "Report must contain at least 5 technical code blocks/diagrams (found {})",
        code_block_count
    );

    // Verify presence of code languages or ASCII diagrams
    let has_rust = content.contains("```rust");
    let has_ascii_or_diag = content.contains("```") && (content.contains("+---") || content.contains("|"));
    assert!(has_rust || has_ascii_or_diag, "Report must include concrete code snippets (Rust) or ASCII architecture diagrams");
}

#[test]
fn test_r1_t2_failure_modes_enumeration_depth() {
    let content = load_report();
    let lower = content.to_lowercase();

    // Must enumerate real-world failure modes across surveyed harnesses
    let failure_patterns = [
        "failure mode",
        "deadlock",
        "lock",
        "exhaustion",
        "blowout",
        "race condition",
    ];

    let found_failures = failure_patterns.iter().filter(|&&p| lower.contains(p)).count();
    assert!(
        found_failures >= 4,
        "Report must document multiple failure modes (matched {} out of {} failure patterns)",
        found_failures,
        failure_patterns.len()
    );
}

#[test]
fn test_r1_t2_comparative_matrix_table_structure() {
    let content = load_report();

    // Check for Markdown table structure (| ... |)
    let table_rows = content.lines().filter(|l| l.trim().starts_with('|') && l.trim().ends_with('|')).count();
    assert!(
        table_rows >= 8,
        "Report must feature comprehensive Markdown comparative matrices (found {} table rows)",
        table_rows
    );

    // Verify key columns exist in comparative tables
    let lower = content.to_lowercase();
    assert!(
        lower.contains("| dimension") || lower.contains("| harness") || lower.contains("| system") || lower.contains("| framework") || lower.contains("| project"),
        "Comparative table must have project/harness/dimension column"
    );
}

#[test]
fn test_r1_t2_no_todo_or_unresolved_placeholders() {
    let content = load_report();

    let forbidden_placeholders = [
        "TODO:",
        "FIXME:",
        "TBD -",
        "[Insert ",
        "placeholder text",
    ];

    for placeholder in forbidden_placeholders {
        assert!(
            !content.contains(placeholder),
            "Report should not contain unfinished placeholder '{}'",
            placeholder
        );
    }
}

// ============================================================================
// Tier 3: Cross-Feature Interactions & Pairwise Coverage
// ============================================================================

#[test]
fn test_r1_t3_blueprint_mapping_to_alfred_implementation_modules() {
    let content = load_report();

    // Verifies that research synthesis explicitly maps to ALFRED code modules
    let alfred_modules = [
        "src/gui/mod.rs",
        "src/gui/server.rs",
        "src/gui/api.rs",
        "src/tools/computer.rs",
    ];

    for module in alfred_modules {
        assert!(
            content.contains(module),
            "Report blueprint must cite target module '{}'",
            module
        );
    }
}

#[test]
fn test_r1_t3_telemetry_and_ipc_contract_alignment() {
    let content = load_report();

    // Verify telemetry fields discussed in report align with REST/WS contracts
    let telemetry_fields = ["cpu", "memory", "active"];
    for field in telemetry_fields {
        assert!(
            content.to_lowercase().contains(field),
            "Report telemetry section must cover '{}' field",
            field
        );
    }

    // Verify WebSocket streaming concepts
    let lower = content.to_lowercase();
    assert!(
        lower.contains("/ws/fleet") || lower.contains("websocket"),
        "Report must reference WebSocket streaming interface"
    );
    assert!(
        lower.contains("status") && (lower.contains("log") || lower.contains("chunk")),
        "Report must reference status transitions and log chunks over WebSocket"
    );
}

#[test]
fn test_r1_t3_computer_use_api_cross_validation() {
    let content = load_report();

    // Win32 API calls discussed in report must match our computer.rs tool implementation
    let expected_win32_apis = [
        "SendInput",
        "AttachThreadInput",
        "DwmGetWindowAttribute",
        "SetForegroundWindow",
    ];

    for api in expected_win32_apis {
        assert!(
            content.contains(api),
            "Report must reference essential Win32 API '{}' used in ALFRED computer use",
            api
        );
    }
}

// ============================================================================
// Tier 4: Real-World Application Scenarios
// ============================================================================

#[test]
fn test_r1_t4_operator_architectural_query_search_simulation() {
    let content = load_report();

    // Scenario: Operator queries knowledge base on how to solve Windows 11 Foreground Lock
    let query = "Foreground Lock";
    let matches: Vec<&str> = content
        .lines()
        .filter(|l| l.contains(query) || l.contains("AttachThreadInput"))
        .collect();

    assert!(
        !matches.is_empty(),
        "Query for Foreground Lock must return relevant architectural guidance"
    );
    assert!(
        matches.iter().any(|line| line.contains("AttachThreadInput") || line.contains("SetForegroundWindow")),
        "Matches for Foreground Lock must explain the AttachThreadInput solution"
    );
}

#[test]
fn test_r1_t4_subagent_dispatch_decision_matrix_extraction() {
    let content = load_report();

    // Scenario: Swarm dispatcher parses report to select agent harness patterns
    assert!(content.contains("OpenClaw"), "Must support OpenClaw pattern lookup");
    assert!(content.contains("Herdr"), "Must support Herdr pattern lookup");
    assert!(content.contains("Claude Code"), "Must support Claude Code pattern lookup");
    assert!(content.contains("OSC 7501"), "Must support OSC 7501 telemetry extraction");

    let has_mitigation = content.to_lowercase().contains("mitigation") || content.to_lowercase().contains("takeaway");
    assert!(has_mitigation, "Report must supply actionable mitigation strategies for production runtimes");
}
