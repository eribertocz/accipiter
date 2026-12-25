//! The codes of the failures of the executor.

use super::*;

#[test]
fn exd_1_5_a_lost_worker_is_acc_exd_worker_lost() {
    assert_eq!(
        ExecutionError::WorkerLost.code(),
        Some(FailureCode::Accipiter(ErrorCode::ExdWorkerLost))
    );
}

#[test]
fn exd_2_2_another_engine_version_stops_the_start() {
    assert_eq!(
        ExecutorStartFailure::EngineVersion
            .startup_code()
            .map(StartupCode::text),
        Some("ACC_EXD_ENGINE_VERSION")
    );
}

fn text(error: &ExecutionError) -> Option<String> {
    error.code().map(|code| match code {
        FailureCode::Accipiter(code) => code.text().to_owned(),
        FailureCode::Execution(code) => code.text().to_owned(),
        FailureCode::Runtime(code) => code.text().to_owned(),
    })
}

#[test]
fn exd_6_1_too_many_rows_is_rexe_01() {
    assert_eq!(
        text(&ExecutionError::RowsExceeded).as_deref(),
        Some("REXE-01")
    );
}

#[test]
fn exd_6_2_too_much_time_is_rexe_02() {
    assert_eq!(
        text(&ExecutionError::TimeExceeded).as_deref(),
        Some("REXE-02")
    );
}

#[test]
fn exd_6_codes_of_the_failures_of_the_engine() {
    let cases = [
        (QueryFailure::ParameterType, "ACC_EXD_PARAMETER_TYPE"),
        (QueryFailure::NotAQuery, "ACC_EXD_NOT_A_QUERY"),
        (
            QueryFailure::SourceUnavailable(None),
            "ACC_EXD_SOURCE_UNAVAILABLE",
        ),
        (
            QueryFailure::SourceEngineMismatch,
            "ACC_EXD_SOURCE_ENGINE_MISMATCH",
        ),
        (
            QueryFailure::ResourcesExceeded { healthy: true },
            "ACC_EXD_RESOURCES_EXCEEDED",
        ),
        (QueryFailure::Runtime("RADD-02".to_owned()), "RADD-02"),
        (QueryFailure::Engine("x".to_owned()), "ACC_EXD_ENGINE_ERROR"),
    ];
    for (failure, expected) in cases {
        assert_eq!(
            text(&ExecutionError::from(failure)).as_deref(),
            Some(expected)
        );
    }
}

#[test]
fn exd_6_6_the_message_of_the_engine_is_only_for_the_restricted_log() {
    let message = "Conversion Error: Could not convert string 'secret-value' to INT32";
    let error = ExecutionError::from(QueryFailure::Engine(message.to_owned()));
    assert!(!format!("{error:?}").contains("secret-value"));
    assert_eq!(
        error.engine_message().map(EngineMessage::restricted_detail),
        Some(message)
    );
}

#[test]
fn exd_6_5_a_runtime_code_has_the_form_of_menura() {
    assert_eq!(
        RuntimeCode::of_raised_message("RDER-01: x").map(|code| code.text().to_owned()),
        Some("RDER-01".to_owned())
    );
    for raised in [
        "XDER-01: x",
        "R-01: x",
        "RDER-001: x",
        "RDER-01 x",
        "Rder-01: x",
    ] {
        assert_eq!(RuntimeCode::of_raised_message(raised), None, "{raised}");
    }
}

#[test]
fn exd_4_7_an_expired_version_is_acc_exd_version_expired() {
    assert_eq!(
        text(&ExecutionError::VersionExpired).as_deref(),
        Some("ACC_EXD_VERSION_EXPIRED")
    );
}

#[test]
fn exd_4_7_a_version_the_store_no_longer_has_is_acc_exd_version_expired() {
    assert_eq!(
        text(&ExecutionError::from(QueryFailure::VersionExpired)).as_deref(),
        Some("ACC_EXD_VERSION_EXPIRED")
    );
}

#[test]
fn exd_4_6_a_version_that_cannot_be_guaranteed_is_rexe_04() {
    assert_eq!(
        text(&ExecutionError::VersionMismatch).as_deref(),
        Some("REXE-04")
    );
}
