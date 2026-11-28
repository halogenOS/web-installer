// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::RefCell;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use byte_io::MemorySource;
use byte_io::testing::FailingSource;

use super::*;
use crate::DeviceState;
use crate::recovery_double::{
    DEVICE_STREAM_ID, DoubleFailure, Record, Recovery, SEND_LIMIT, StreamMessage, Transfers,
    VERSION, VERSION_WITH_CHECKSUM, connect, message, sum,
};

// The block size of the AOSP host, 64 KiB (SIDELOAD_HOST_BLOCK_SIZE in
// packages/modules/adb/client/commandline.cpp of android-17.0.0_r1).
const BLOCK: usize = 64 * 1024;
const MIB: u32 = 1024 * 1024;
const SIDELOAD_BANNER: &[u8] = b"sideload::ro.product.name=phone;features=";

struct Outcome {
    result: Result<SideloadOutcome<DoubleFailure>, SideloadError<DoubleFailure>>,
    progress: Vec<SideloadProgress>,
    record: Record,
}

fn zip(len: usize) -> Vec<u8> {
    (0..len)
        .map(|index| u8::try_from(index % 251).unwrap())
        .collect()
}

fn ask(request: &'static [u8]) -> Vec<StreamMessage> {
    vec![StreamMessage::Write(request)]
}

fn sideload_recovery(turns: Vec<Vec<StreamMessage>>) -> Recovery {
    Recovery::new(connect(VERSION, MIB, SIDELOAD_BANNER), turns)
}

fn run_on(recovery: Recovery, zip: &dyn ByteSource) -> Outcome {
    let record = Rc::clone(&recovery.record);
    let progress = RefCell::new(Vec::new());
    let mut on_progress = |reported| progress.borrow_mut().push(reported);
    let future = pin!(sideload(recovery, zip, &mut on_progress));
    let Poll::Ready(result) = future.poll(&mut Context::from_waker(Waker::noop())) else {
        panic!("the recovery answers every transfer at once");
    };
    Outcome {
        result,
        progress: progress.take(),
        record: record.take(),
    }
}

fn run(recovery: Recovery, zip: &[u8]) -> Outcome {
    run_on(recovery, &MemorySource::new(zip.to_vec()))
}

fn blocks_of(zip: &[u8], numbers: &[u64]) -> Vec<(u64, Vec<u8>)> {
    numbers
        .iter()
        .map(|&number| {
            let start = usize::try_from(number).unwrap() * BLOCK;
            (number, zip[start..zip.len().min(start + BLOCK)].to_vec())
        })
        .collect()
}

fn greeting_error(greeting: Transfers) -> SideloadError<DoubleFailure> {
    run(Recovery::new(greeting, vec![ask(b"DONEDONE")]), &zip(10))
        .result
        .unwrap_err()
}

fn breach(outcome: Outcome) -> ProtocolBreach {
    match outcome.result {
        Err(SideloadError::Protocol(breach)) => breach,
        other => panic!("expected a protocol breach, got {other:?}"),
    }
}

fn header(words: [u32; 6]) -> Vec<u8> {
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

#[test]
fn the_host_connects_as_the_aosp_host_and_opens_the_sideload_host_service() {
    let zip = zip(3 * BLOCK + 10);
    let outcome = run(sideload_recovery(vec![ask(b"DONEDONE")]), &zip);
    assert!(matches!(
        outcome.result,
        Ok(SideloadOutcome {
            end: SideloadEnd::Done,
            closing: Ok(())
        })
    ));
    let cnxn = 0x4e58_4e43;
    let open = 0x4e45_504f;
    let service = format!("sideload-host:{}:65536\0", zip.len());
    let host_stream_id = outcome.record.messages[1].arg0;
    assert_ne!(host_stream_id, 0);
    assert_eq!(
        outcome.record.transfers[..4],
        [
            header([cnxn, 0x0100_0001, MIB, 6, sum(b"host::"), !cnxn]),
            b"host::".to_vec(),
            header([
                open,
                host_stream_id,
                0,
                u32::try_from(service.len()).unwrap(),
                0,
                !open
            ]),
            service.into_bytes(),
        ]
    );
}

#[test]
fn the_host_acknowledges_the_end_and_closes_the_stream() {
    let outcome = run(sideload_recovery(vec![ask(b"DONEDONE")]), &zip(10));
    let ends: Vec<_> = outcome.record.messages[2..]
        .iter()
        .map(|message| (&message.command, message.arg1))
        .collect();
    assert_eq!(
        ends,
        [(b"OKAY", DEVICE_STREAM_ID), (b"CLSE", DEVICE_STREAM_ID)]
    );
}

#[test]
fn a_device_that_asks_for_authorization_is_not_a_recovery_in_sideload() {
    let error = greeting_error(message(*b"AUTH", 1, 0, &[0x55; 20], 0));
    assert!(matches!(error, SideloadError::AuthorizationRequested));
}

#[test]
fn a_device_in_another_state_is_named_by_the_state_of_its_banner() {
    for (banner, state) in [
        (&b"device::ro.product.name=phone"[..], DeviceState::Device),
        (b"recovery::", DeviceState::Recovery),
        (b"rescue::", DeviceState::Rescue),
        (b"bootloader::", DeviceState::Bootloader),
        (b"host::", DeviceState::Host),
    ] {
        let error = greeting_error(connect(VERSION, MIB, banner));
        assert!(
            matches!(error, SideloadError::NotInSideload(named) if named == state),
            "{error:?} for {state}"
        );
    }
}

#[test]
fn a_banner_state_outside_the_adb_states_is_unknown() {
    let error = greeting_error(connect(VERSION, MIB, b"fastbootd::"));
    assert!(matches!(error, SideloadError::UnknownDeviceState(state) if state == "fastbootd"));
}

#[test]
fn messages_before_the_cnxn_of_the_device_are_ignored() {
    let mut greeting = message(*b"CLSE", 3, 9, &[], 0);
    greeting.extend(connect(VERSION, MIB, SIDELOAD_BANNER));
    let outcome = run(Recovery::new(greeting, vec![ask(b"DONEDONE")]), &zip(10));
    assert!(matches!(
        outcome.result,
        Ok(SideloadOutcome {
            end: SideloadEnd::Done,
            closing: Ok(())
        })
    ));
}

#[test]
fn a_close_in_answer_to_the_open_is_a_refused_service() {
    let mut recovery = sideload_recovery(vec![ask(b"DONEDONE")]);
    recovery.open_reply = StreamMessage::Close;
    let outcome = run(recovery, &zip(10));
    assert!(matches!(outcome.result, Err(SideloadError::ServiceRefused)));
}

#[test]
fn blocks_go_out_in_the_order_asked_and_as_often_as_asked() {
    let zip = zip(3 * BLOCK + 1000);
    let outcome = run(
        sideload_recovery(vec![
            ask(b"00000002"),
            ask(b"00000000"),
            ask(b"00000002"),
            ask(b"00000003"),
            ask(b"00000001"),
            ask(b"DONEDONE"),
        ]),
        &zip,
    );
    assert!(matches!(
        outcome.result,
        Ok(SideloadOutcome {
            end: SideloadEnd::Done,
            closing: Ok(())
        })
    ));
    assert_eq!(outcome.record.blocks, blocks_of(&zip, &[2, 0, 2, 3, 1]));
}

#[test]
fn progress_counts_each_block_once_and_ends_at_the_size_of_the_zip() {
    let zip = zip(2 * BLOCK + 1000);
    let outcome = run(
        sideload_recovery(vec![
            ask(b"00000001"),
            ask(b"00000001"),
            ask(b"00000002"),
            ask(b"00000000"),
            ask(b"DONEDONE"),
        ]),
        &zip,
    );
    let size = u64::try_from(zip.len()).unwrap();
    let sent: Vec<u64> = outcome
        .progress
        .iter()
        .map(|progress| progress.sent)
        .collect();
    assert_eq!(sent, [65536, 65536 + 1000, 2 * 65536 + 1000]);
    assert!(
        outcome
            .progress
            .iter()
            .all(|progress| progress.size == size)
    );
}

#[test]
fn the_last_block_is_as_short_as_the_rest_of_the_zip() {
    let zip = zip(BLOCK + 1000);
    let outcome = run(
        sideload_recovery(vec![ask(b"00000001"), ask(b"DONEDONE")]),
        &zip,
    );
    assert_eq!(outcome.record.blocks, [(1, zip[BLOCK..].to_vec())]);
}

#[test]
fn a_block_goes_out_in_messages_of_the_max_payload_of_the_device() {
    let zip = zip(BLOCK);
    let recovery = Recovery::new(
        connect(VERSION, 4096, SIDELOAD_BANNER),
        vec![ask(b"00000000"), ask(b"DONEDONE")],
    );
    let outcome = run(recovery, &zip);
    assert_eq!(outcome.record.write_lens, [4096; 16]);
    assert_eq!(outcome.record.blocks, blocks_of(&zip, &[0]));
}

#[test]
fn a_block_goes_out_in_messages_of_the_send_limit_of_the_link() {
    let zip = zip(BLOCK);
    let outcome = run(
        sideload_recovery(vec![ask(b"00000000"), ask(b"DONEDONE")]),
        &zip,
    );
    assert_eq!(outcome.record.write_lens, [SEND_LIMIT; 4]);
}

#[test]
fn a_request_split_over_two_messages_asks_for_one_block() {
    let zip = zip(2 * BLOCK);
    let outcome = run(
        sideload_recovery(vec![
            vec![StreamMessage::Write(b"0000"), StreamMessage::Write(b"0001")],
            ask(b"DONEDONE"),
        ]),
        &zip,
    );
    assert_eq!(outcome.record.blocks, blocks_of(&zip, &[1]));
}

#[test]
fn failfail_ends_the_sideload_as_failed_and_the_host_closes_the_stream() {
    let outcome = run(sideload_recovery(vec![ask(b"FAILFAIL")]), &zip(10));
    assert!(matches!(
        outcome.result,
        Ok(SideloadOutcome {
            end: SideloadEnd::Failed,
            closing: Ok(())
        })
    ));
    assert_eq!(&outcome.record.messages.last().unwrap().command, b"CLSE");
}

#[test]
fn a_block_past_the_end_of_the_zip_is_a_breach() {
    let outcome = run(sideload_recovery(vec![ask(b"00000001")]), &zip(BLOCK));
    assert!(matches!(
        breach(outcome),
        ProtocolBreach::BlockPastEnd {
            block: 1,
            size: 65536
        }
    ));
}

#[test]
fn a_request_that_is_no_block_number_and_no_end_is_a_breach() {
    let outcome = run(sideload_recovery(vec![ask(b"0000001x")]), &zip(10));
    assert!(
        matches!(breach(outcome), ProtocolBreach::BadRequest(request) if request == b"0000001x")
    );
}

#[test]
fn a_message_with_a_bad_magic_is_a_breach() {
    let mut greeting = connect(VERSION, MIB, SIDELOAD_BANNER);
    greeting[0][20..].copy_from_slice(&0x1234_5678_u32.to_le_bytes());
    let error = greeting_error(greeting);
    assert!(matches!(
        error,
        SideloadError::Protocol(ProtocolBreach::BadMagic {
            command: 0x4e58_4e43,
            magic: 0x1234_5678
        })
    ));
}

#[test]
fn a_bad_checksum_is_a_breach_where_the_version_has_checksums() {
    let greeting = message(*b"CNXN", VERSION_WITH_CHECKSUM, MIB, SIDELOAD_BANNER, 1);
    let error = greeting_error(greeting);
    assert!(matches!(
        error,
        SideloadError::Protocol(ProtocolBreach::BadChecksum { data_check: 1, .. })
    ));
}

#[test]
fn the_checksum_is_not_checked_where_the_version_skips_it() {
    let greeting = message(*b"CNXN", VERSION, MIB, SIDELOAD_BANNER, 1);
    let outcome = run(Recovery::new(greeting, vec![ask(b"DONEDONE")]), &zip(10));
    assert!(matches!(
        outcome.result,
        Ok(SideloadOutcome {
            end: SideloadEnd::Done,
            closing: Ok(())
        })
    ));
}

#[test]
fn a_sideload_with_checksums_sends_every_block() {
    let zip = zip(BLOCK + 10);
    let recovery = Recovery::new(
        connect(VERSION_WITH_CHECKSUM, MIB, SIDELOAD_BANNER),
        vec![ask(b"00000001"), ask(b"00000000"), ask(b"DONEDONE")],
    );
    let outcome = run(recovery, &zip);
    assert!(matches!(
        outcome.result,
        Ok(SideloadOutcome {
            end: SideloadEnd::Done,
            closing: Ok(())
        })
    ));
    assert_eq!(outcome.record.blocks, blocks_of(&zip, &[1, 0]));
}

#[test]
fn a_payload_longer_than_the_max_payload_is_a_breach() {
    let recovery = Recovery::new(
        connect(VERSION, 4096, SIDELOAD_BANNER),
        vec![ask(&[b'0'; 4097])],
    );
    assert!(matches!(
        breach(run(recovery, &zip(10))),
        ProtocolBreach::PayloadTooLong {
            data_length: 4097,
            max_payload: 4096,
            ..
        }
    ));
}

#[test]
fn a_device_without_a_max_payload_is_a_breach() {
    let error = greeting_error(connect(VERSION, 0, SIDELOAD_BANNER));
    assert!(matches!(
        error,
        SideloadError::Protocol(ProtocolBreach::NoMaxPayload)
    ));
}

#[test]
fn an_okay_while_the_host_waits_for_a_request_is_out_of_order() {
    let outcome = run(sideload_recovery(vec![vec![StreamMessage::Okay]]), &zip(10));
    assert!(matches!(
        breach(outcome),
        ProtocolBreach::Unexpected {
            command: Command::Okay,
            arg0: DEVICE_STREAM_ID,
            ..
        }
    ));
}

#[test]
fn a_close_before_the_end_is_a_breach() {
    let outcome = run(
        sideload_recovery(vec![vec![StreamMessage::Close]]),
        &zip(10),
    );
    assert!(matches!(breach(outcome), ProtocolBreach::StreamClosed));
}

#[test]
fn a_link_that_breaks_in_the_middle_ends_the_sideload_with_its_error() {
    let zip = zip(2 * BLOCK);
    let mut recovery =
        sideload_recovery(vec![ask(b"00000000"), ask(b"00000001"), ask(b"DONEDONE")]);
    recovery.breaks_after_turns = Some(2);
    let outcome = run(recovery, &zip);
    assert!(matches!(
        outcome.result,
        Err(SideloadError::Link(DoubleFailure::Broken))
    ));
    assert_eq!(outcome.record.blocks, blocks_of(&zip, &[0]));
}

#[test]
fn the_end_stands_when_the_messages_closing_the_stream_fail() {
    let mut recovery = sideload_recovery(vec![ask(b"DONEDONE")]);
    recovery.breaks_after_turns = Some(1);
    let outcome = run(recovery, &zip(10));
    assert!(matches!(
        outcome.result,
        Ok(SideloadOutcome {
            end: SideloadEnd::Done,
            closing: Err(DoubleFailure::Broken)
        })
    ));
}

#[test]
fn more_than_one_request_waiting_is_a_breach_and_gets_no_okay() {
    let outcome = run(sideload_recovery(vec![ask(b"000000000")]), &zip(10));
    let after_open = outcome.record.messages.len() - 2;
    assert!(
        matches!(breach(outcome), ProtocolBreach::BadRequest(request) if request == b"000000000")
    );
    assert_eq!(after_open, 0);
}

#[test]
fn a_request_that_grows_past_its_length_over_two_messages_is_a_breach() {
    let outcome = run(
        sideload_recovery(vec![vec![
            StreamMessage::Write(b"0000"),
            StreamMessage::Write(b"00000"),
        ]]),
        &zip(10),
    );
    let okays = outcome
        .record
        .messages
        .iter()
        .filter(|message| &message.command == b"OKAY")
        .count();
    assert_eq!(okays, 1);
    assert!(
        matches!(breach(outcome), ProtocolBreach::BadRequest(request) if request == b"000000000")
    );
}

#[test]
fn an_okay_to_the_open_without_a_stream_id_is_out_of_order() {
    let mut recovery = sideload_recovery(vec![ask(b"DONEDONE")]);
    recovery.device_stream_id = 0;
    assert!(matches!(
        breach(run(recovery, &zip(10))),
        ProtocolBreach::Unexpected {
            command: Command::Okay,
            arg0: 0,
            ..
        }
    ));
}

#[test]
fn a_write_from_another_stream_of_the_device_is_out_of_order() {
    let recovery = sideload_recovery(vec![vec![StreamMessage::WriteFromStream(
        DEVICE_STREAM_ID + 1,
        b"DONEDONE",
    )]]);
    assert!(matches!(
        breach(run(recovery, &zip(10))),
        ProtocolBreach::Unexpected {
            command: Command::Wrte,
            arg0,
            ..
        } if arg0 == DEVICE_STREAM_ID + 1
    ));
}

#[test]
fn an_empty_zip_is_refused_before_the_host_sends_anything() {
    let outcome = run(sideload_recovery(vec![ask(b"DONEDONE")]), &[]);
    assert!(matches!(outcome.result, Err(SideloadError::EmptyZip)));
    assert!(outcome.record.transfers.is_empty());
}

#[test]
fn a_receive_longer_than_asked_for_is_a_link_contract_error() {
    let greeting = connect(VERSION, MIB, SIDELOAD_BANNER).concat();
    let received = greeting.len();
    let mut recovery = Recovery::new(vec![greeting], vec![ask(b"DONEDONE")]);
    recovery.ignores_receive_limit = true;
    let outcome = run(recovery, &zip(10));
    assert!(matches!(
        outcome.result,
        Err(SideloadError::LinkContract { limit: 24, received: got }) if got == received
    ));
}

#[test]
fn a_zip_that_cannot_be_read_ends_the_sideload_with_the_read_error() {
    let zip = FailingSource::new(zip(2 * BLOCK));
    zip.fail_reads_of(65536..65537);
    let outcome = run_on(
        sideload_recovery(vec![ask(b"00000000"), ask(b"00000001")]),
        &zip,
    );
    assert!(matches!(outcome.result, Err(SideloadError::Read(_))));
    assert_eq!(outcome.record.blocks.len(), 1);
}
