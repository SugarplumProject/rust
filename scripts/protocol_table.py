"""The table of the server's routines, which the definitions have from SkyLight's tables of stubs."""

# The subsystems that a client sends requests to. The others are those of the callbacks, which WindowServer sends to a client.
SUBSYSTEMS = {
    "CGXCGXRendezvous_subsystem": "Rendezvous",
    "CGXCGXServices_subsystem": "Services",
    "CGXCGXWindowServer_subsystem": "WindowServer",
    "WSXServicesRelocated_subsystem": "ServicesRelocated",
    "WSXServerRelocated_subsystem": "ServerRelocated",
}
CALLBACKS = {"CGYCGYEventTap_subsystem", "CGYCGYSpinControl_subsystem"}


def routine_table(rows, header, problem):
    """The table in Rust, sorted by the message's id."""
    if unknown := {row["subsystem"] for row in rows} - set(SUBSYSTEMS) - CALLBACKS:
        raise problem(f"the table has the subsystem {min(unknown)}, and nothing here knows who sends its messages")
    served = sorted((row for row in rows if row["subsystem"] in SUBSYSTEMS), key=lambda row: row["id"])
    if len({row["id"] for row in served}) != len(served):
        raise problem("the table has two requests with one id")
    lines = [
        f"    Routine {{ subsystem: Subsystem::{SUBSYSTEMS[row['subsystem']]}, id: MessageId({row['id']}), name: \"{row['routine']}\", "
        f"size: RequestSize::{size(row['size'])}, complex: {is_complex(row['complex'])} }},"
        for row in served
    ]
    return "\n".join([
        header,
        "",
        "use crate::routine::{RequestSize, Routine, Subsystem};",
        "use sugarplum_models::MessageId;",
        "",
        "/// Every routine, sorted by message id.",
        "#[rustfmt::skip]",
        f"pub static ROUTINES: [Routine; {len(served)}] = [",
        *lines,
        "];",
        "",
    ])


def size(value):
    """The bytes that a stub accepts: a number, or the least and the most, which it need not say."""
    if value is None:
        return "Unknown"
    if isinstance(value, int):
        return f"Fixed({value})"
    least, most = value
    return f"AtLeast({least})" if most is None else f"Between({least}, {most})"


def is_complex(value):
    return "None" if value is None else f"Some({'true' if value else 'false'})"


def self_test():
    def row(subsystem, number, name, bytes_, value):
        return {"subsystem": f"{subsystem}_subsystem", "id": number, "routine": name, "size": bytes_, "complex": value}

    rows = [
        row("CGXCGXWindowServer", 29800, "NewConnectionPort", [68, 1092], True),
        row("CGXCGXRendezvous", 29010, "GetSessionPort", 24, False),
        row("CGYCGYEventTap", 1, "PostEventTapData", 48, False),
        row("CGXCGXServices", 29244, "SessionQueueBarrier", None, None),
        row("WSXServerRelocated", 29900, "GetMost", [48, None], True),
    ]
    text = routine_table(rows, "// Written.", ValueError)
    assert [line.strip() for line in text.splitlines() if " name: " in line] == [
        'Routine { subsystem: Subsystem::Rendezvous, id: MessageId(29010), name: "GetSessionPort", size: RequestSize::Fixed(24), complex: Some(false) },',
        'Routine { subsystem: Subsystem::Services, id: MessageId(29244), name: "SessionQueueBarrier", size: RequestSize::Unknown, complex: None },',
        'Routine { subsystem: Subsystem::WindowServer, id: MessageId(29800), name: "NewConnectionPort", size: RequestSize::Between(68, 1092), complex: Some(true) },',
        'Routine { subsystem: Subsystem::ServerRelocated, id: MessageId(29900), name: "GetMost", size: RequestSize::AtLeast(48), complex: Some(true) },',
    ], text
    assert "[Routine; 4]" in text, text
    for changed, message in ((row("Other", 1, "Other", 24, False), "Other_subsystem"), (row("CGXCGXServices", 29010, "Twice", 24, False), "one id")):
        try:
            routine_table([*rows, changed], "", ValueError)
        except ValueError as problem:
            assert message in str(problem), problem
        else:
            raise AssertionError(message)
