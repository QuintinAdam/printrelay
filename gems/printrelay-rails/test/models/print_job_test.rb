# frozen_string_literal: true

require "test_helper"

class PrintJobTest < ActiveSupport::TestCase
  test "claims oldest queued job and increments attempts" do
    station, = create_station_with_token
    first = PrintRelay.print(station: station, printer: "P1", kind: "pdf_uri", title: "Slip 1", content_url: "https://example.com/1.pdf")
    PrintRelay.print(station: station, printer: "P1", kind: "pdf_uri", title: "Slip 2", content_url: "https://example.com/2.pdf")

    claimed = PrintRelay::PrintJob.claim_next_for!(station)
    assert_equal first.id, claimed.id
    assert_equal "claimed", claimed.status
    assert_equal 1, claimed.attempts
    assert_not_nil claimed.claimed_at
  end

  test "re-claims stale pdf job past claim_timeout" do
    station, = create_station_with_token
    job = PrintRelay.print(station: station, printer: "P1", kind: "pdf_uri", title: "Stale PDF", content_url: "https://example.com/1.pdf")
    job.update!(status: "claimed", claimed_at: 3.minutes.ago, attempts: 1)

    reclaimed = PrintRelay::PrintJob.claim_next_for!(station)
    assert_equal job.id, reclaimed.id
    assert_equal 2, reclaimed.attempts
  end

  test "expires queued raw_base64 jobs past raw_job_ttl and marks stale claimed raw jobs failed" do
    station, = create_station_with_token
    expired_raw = PrintRelay.print(
      station: station,
      printer: "P1",
      kind: "raw_base64",
      title: "Old Receipt",
      content: Base64.strict_encode64("old")
    )
    expired_raw.update_columns(created_at: 5.minutes.ago)

    unconfirmed_raw = PrintRelay.print(
      station: station,
      printer: "P1",
      kind: "raw_base64",
      title: "Claimed Drawer Kick",
      content: Base64.strict_encode64("kick")
    )
    unconfirmed_raw.update_columns(status: "claimed", claimed_at: 5.minutes.ago)

    assert_nil PrintRelay::PrintJob.claim_next_for!(station)

    assert_equal "canceled", expired_raw.reload.status
    assert_equal "expired", expired_raw.error_code
    assert_nil expired_raw.content_base64

    assert_equal "failed", unconfirmed_raw.reload.status
    assert_equal "unconfirmed", unconfirmed_raw.error_code
    assert_nil unconfirmed_raw.content_base64
  end

  test "kick_drawer encodes ESC/POS Pin 2 and Pin 5 pulses" do
    station, = create_station_with_token
    job2 = PrintRelay.kick_drawer(station: station, printer: "Receipt", pulse: :pin2)
    job5 = PrintRelay.kick_drawer(station: station, printer: "Receipt", pulse: :pin5)

    assert_equal "raw_base64", job2.kind
    assert_equal "\x1Bp\x00\x19\xFA".b, Base64.strict_decode64(job2.content_base64)
    assert_equal "\x1Bp\x01\x19\xFA".b, Base64.strict_decode64(job5.content_base64)
    assert_raises(ArgumentError) { PrintRelay.kick_drawer(station: station, printer: "Receipt", pulse: :pin9) }
  end

  test "terminal transitions clear content_base64" do
    station, = create_station_with_token
    job = PrintRelay.print(station: station, printer: "P1", kind: "pdf_base64", title: "Label", content: Base64.strict_encode64("%PDF-1.4"))

    job.mark_printing!
    assert_equal "printing", job.reload.status
    assert_not_nil job.content_base64

    job.mark_printed!
    assert_equal "printed", job.reload.status
    assert_nil job.content_base64
    assert_not_nil job.printed_at
  end
end
