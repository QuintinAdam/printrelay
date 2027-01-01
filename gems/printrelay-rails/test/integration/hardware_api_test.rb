# frozen_string_literal: true

require "test_helper"

class HardwareApiTest < ActionDispatch::IntegrationTest
  test "POST /api/hardware/v1/pair exchanges valid code for station token and rejects reuse" do
    _, code = PrintRelay.generate_pairing_code(
      account_id: "acct-1",
      account_slug: "acme-hq",
      account_name: "Acme Warehouse"
    )

    post "/api/hardware/v1/pair",
         params: {
           pairing_code: code,
           name: "Shipping Desk",
           os: "linux",
           arch: "x64",
           app_version: "0.1.0",
           agent_version: "0.1.0",
           background_printing: true
         }.to_json,
         headers: { "Content-Type" => "application/json" }

    assert_response :created
    body = response.parsed_body
    assert_equal 1, body["api_version"]
    assert body["station_token"].start_with?("prst_")
    assert_equal "actioncable", body["transport"]
    assert body["cable_url"].end_with?("/cable")
    assert_equal "acme-hq", body.dig("account", "slug")

    # Second use -> 422
    post "/api/hardware/v1/pair",
         params: { pairing_code: code, name: "Shipping Desk 2" }.to_json,
         headers: { "Content-Type" => "application/json" }

    assert_response :unprocessable_entity
    assert_equal "invalid_pairing_code", response.parsed_body.dig("error", "code")
  end

  test "POST /api/hardware/v1/pair respects rate_limiter hook" do
    PrintRelay.configure { |c| c.rate_limiter = ->(_req) { false } }
    _, code = PrintRelay.generate_pairing_code

    post "/api/hardware/v1/pair",
         params: { pairing_code: code, name: "Blocked PC" }.to_json,
         headers: { "Content-Type" => "application/json" }

    assert_response :too_many_requests
    assert_equal "rate_limited", response.parsed_body.dig("error", "code")
  end

  test "authenticated endpoints reject missing, invalid, and revoked tokens with 401" do
    post "/api/hardware/v1/heartbeat", params: {}.to_json, headers: { "Content-Type" => "application/json" }
    assert_response :unauthorized
    assert_equal "missing_token", response.parsed_body.dig("error", "code")

    post "/api/hardware/v1/heartbeat", params: {}.to_json, headers: auth_headers("prst_bogus_token")
    assert_response :unauthorized
    assert_equal "invalid_token", response.parsed_body.dig("error", "code")

    station, token = create_station_with_token
    station.revoke!

    post "/api/hardware/v1/heartbeat", params: {}.to_json, headers: auth_headers(token)
    assert_response :unauthorized
    assert_equal "invalid_token", response.parsed_body.dig("error", "code")
  end

  test "malformed JSON returns 400 malformed_json" do
    _, token = create_station_with_token
    post "/api/hardware/v1/heartbeat", params: "{not-json", headers: auth_headers(token)
    assert_response :bad_request
    assert_equal "malformed_json", response.parsed_body.dig("error", "code")
  end

  test "POST /api/hardware/v1/heartbeat updates station state and returns assigned printers" do
    station, token = create_station_with_token(assigned_roles: { "ticket" => "Brother_HL_L5200DW" })

    post "/api/hardware/v1/heartbeat",
         params: {
           os: "linux",
           arch: "arm64",
           agent_version: "0.2.0",
           printers: [
             {
               name: "tcp://192.168.1.50:9100",
               display_name: "Counter Receipt",
               state: "online",
               is_default: false,
               is_thermal: true,
               connection: "lan_9100",
               bins: [],
               papers: ["80mm"],
               drawer_open: false
             }
           ],
           diagnostics: { queue_depth: 0, last_error: nil, held_jobs: [] }
         }.to_json,
         headers: auth_headers(token)

    assert_response :ok
    body = response.parsed_body
    assert_equal true, body["ok"]
    assert_equal 0, body["pending_jobs_count"]
    assert_equal "Brother_HL_L5200DW", body.dig("assigned_printers", "roles", "ticket")
    assert_equal "0.2.0", station.reload.agent_version
    assert_equal false, station.printers.first["drawer_open"]
  end

  test "GET /api/hardware/v1/jobs/next and POST /api/hardware/v1/jobs/:id/status full lifecycle" do
    printed_ids = []
    PrintRelay.configure { |c| c.on_job_printed = ->(job, _st) { printed_ids << job.id } }

    station, token = create_station_with_token

    # No job waiting -> 204
    get "/api/hardware/v1/jobs/next", headers: auth_headers(token)
    assert_response :no_content

    job = PrintRelay.print(
      station: station,
      printer: "Brother_HL_L5200DW",
      kind: "pdf_base64",
      title: "Packing Slip #1042",
      content: Base64.strict_encode64("%PDF-1.4"),
      options: { bin: "Tray 2", paper: "Letter", rotate: 0, fit_to_page: true, copies: 1 }
    )

    get "/api/hardware/v1/jobs/next", headers: auth_headers(token)
    assert_response :ok
    assert_equal job.id, response.parsed_body.dig("job", "id")
    assert_equal 1, response.parsed_body.dig("job", "attempts")

    # Invalid status -> 422
    post "/api/hardware/v1/jobs/#{job.id}/status",
         params: { status: "exploded" }.to_json,
         headers: auth_headers(token)
    assert_response :unprocessable_entity
    assert_equal "invalid_status", response.parsed_body.dig("error", "code")

    # printing
    post "/api/hardware/v1/jobs/#{job.id}/status",
         params: { status: "printing" }.to_json,
         headers: auth_headers(token)
    assert_response :ok
    assert_equal "printing", response.parsed_body["status"]

    # printed
    post "/api/hardware/v1/jobs/#{job.id}/status",
         params: { status: "printed" }.to_json,
         headers: auth_headers(token)
    assert_response :ok
    assert_equal "printed", response.parsed_body["status"]
    assert_nil job.reload.content_base64
    assert_equal [job.id], printed_ids

    # duplicate printed is idempotent and does not re-fire hook
    post "/api/hardware/v1/jobs/#{job.id}/status",
         params: { status: "printed" }.to_json,
         headers: auth_headers(token)
    assert_response :ok
    assert_equal "printed", response.parsed_body["status"]
    assert_equal [job.id], printed_ids

    # failed on terminal job is ignored
    post "/api/hardware/v1/jobs/#{job.id}/status",
         params: { status: "failed", error_code: "late_err" }.to_json,
         headers: auth_headers(token)
    assert_response :ok
    assert_equal "printed", response.parsed_body["status"]
  end

  test "PATCH /api/hardware/v1/station/printers validates role and updates assigned_printers" do
    _, token = create_station_with_token

    patch "/api/hardware/v1/station/printers",
          params: { role: "invalid role!", printer_name: "P1" }.to_json,
          headers: auth_headers(token)
    assert_response :unprocessable_entity
    assert_equal "invalid_role", response.parsed_body.dig("error", "code")

    patch "/api/hardware/v1/station/printers",
          params: { role: "receipt", printer_name: "tcp://192.168.1.50:9100" }.to_json,
          headers: auth_headers(token)
    assert_response :ok
    assert_equal "tcp://192.168.1.50:9100", response.parsed_body.dig("assigned_printers", "roles", "receipt")
  end

  test "DELETE /api/hardware/v1/station revokes station and returns 204" do
    _, token = create_station_with_token

    delete "/api/hardware/v1/station", headers: auth_headers(token)
    assert_response :no_content

    get "/api/hardware/v1/jobs/next", headers: auth_headers(token)
    assert_response :unauthorized
  end

  test "POST /api/hardware/v1/diagnostics enforces 256 KB limit and returns 201" do
    _, token = create_station_with_token

    oversized = { summary: "huge", payload: { logs: "x" * (260 * 1024) } }.to_json
    post "/api/hardware/v1/diagnostics", params: oversized, headers: auth_headers(token)
    assert_response :content_too_large
    assert_equal "diagnostics_too_large", response.parsed_body.dig("error", "code")

    post "/api/hardware/v1/diagnostics",
         params: { summary: "Tray check", payload: { os: "linux", printers: [], recent_logs: [] } }.to_json,
         headers: auth_headers(token)
    assert_response :created
    assert response.parsed_body["id"].present?
    assert response.parsed_body["created_at"].present?
  end

  test "POST /api/hardware/v1/crashes stores idempotent crash reports and returns 201" do
    _, token = create_station_with_token
    crash_id = SecureRandom.uuid
    payload = {
      crashes: [
        {
          id: crash_id,
          occurred_at: Time.current.utc.iso8601,
          source: "agent",
          kind: "panic",
          message: "Simulated crash report",
          app_version: "0.1.0",
          agent_version: "0.1.0",
          os: "linux",
          details: { step: "spool" }
        }
      ]
    }.to_json

    post "/api/hardware/v1/crashes", params: payload, headers: auth_headers(token)
    assert_response :created
    assert_equal [crash_id], response.parsed_body["accepted"]

    post "/api/hardware/v1/crashes", params: payload, headers: auth_headers(token)
    assert_response :created
    assert_equal [crash_id], response.parsed_body["accepted"]
    assert_equal 1, PrintRelay::CrashReport.count
  end
end
