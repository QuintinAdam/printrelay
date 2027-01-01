# frozen_string_literal: true

module PrintRelay
  class PrintJob < ApplicationRecord
    self.table_name = "printrelay_print_jobs"
    KINDS = %w[pdf_uri pdf_base64 raw_base64].freeze
    RETRYABLE_KINDS = %w[pdf_uri pdf_base64].freeze
    STATUSES = %w[queued claimed printing printed failed canceled].freeze

    belongs_to :station, class_name: "PrintRelay::Station", foreign_key: :hardware_station_id, optional: true

    scope :recent, -> { order(created_at: :desc, id: :desc) }
    scope :waiting, -> { where(status: %w[queued claimed]) }
    scope :pending_for, ->(station) { waiting.where(hardware_station_id: station.id) }

    validates :hardware_station_id, :printer_name, :title, presence: true
    validates :kind, inclusion: { in: KINDS }
    validates :status, inclusion: { in: STATUSES }

    def self.postgresql?
      connection.adapter_name.to_s.match?(/postgres/i)
    end

    def self.claim_next_for!(station)
      transaction do
        now = Time.current
        claim_timeout = PrintRelay.configuration.claim_timeout
        station_jobs = where(hardware_station_id: station.id)

        expire_raw_jobs!(station_jobs, now)
        PrintRelay.configuration.before_claim_job&.call(station, station_jobs, now)

        query = station_jobs
                .where("status = 'queued' OR (status = 'claimed' AND kind <> 'raw_base64' AND claimed_at < ?)", claim_timeout.ago(now))
                .order(created_at: :asc, id: :asc)
        query = query.lock("FOR UPDATE SKIP LOCKED") if postgresql?

        job = query.first
        return nil unless job

        job.update!(status: "claimed", claimed_at: now, attempts: job.attempts + 1)
        job
      end
    end

    def self.expire_raw_jobs!(jobs, now = Time.current)
      raw_ttl = PrintRelay.configuration.raw_job_ttl
      claim_timeout = PrintRelay.configuration.claim_timeout
      raw = jobs.where(kind: "raw_base64")

      raw.where(status: "queued").where(created_at: ...raw_ttl.ago(now)).update_all(
        status: "canceled",
        error_code: "expired",
        content_base64: nil,
        updated_at: now,
        error_message: "The station did not pick up this raw job in time, so it was not printed."
      )

      raw.where(status: "claimed").where(claimed_at: ...claim_timeout.ago(now)).update_all(
        status: "failed",
        error_code: "unconfirmed",
        content_base64: nil,
        failed_at: now,
        updated_at: now,
        error_message: "The station claimed this raw job but never confirmed whether it printed."
      )
    end
    private_class_method :expire_raw_jobs!

    def mark_printing!
      now = Time.current
      update!(status: "printing", started_at: started_at || now)
    end

    def mark_printed!
      update!(
        status: "printed",
        printed_at: Time.current,
        content_base64: nil,
        error_code: nil,
        error_message: nil
      )
    end

    def mark_failed!(error_code: nil, error_message: nil)
      update!(
        status: "failed",
        failed_at: Time.current,
        content_base64: nil,
        error_code: error_code.to_s.strip.truncate(100).presence,
        error_message: error_message.to_s.strip.truncate(500).presence
      )
    end

    def mark_canceled!(error_code: nil, error_message: nil)
      update!(
        status: "canceled",
        content_base64: nil,
        error_code: error_code.to_s.strip.truncate(100).presence,
        error_message: error_message.to_s.strip.truncate(500).presence
      )
    end

    def printed? = status == "printed"
    def failed? = status == "failed"
    def canceled? = status == "canceled"
    def retryable_kind? = RETRYABLE_KINDS.include?(kind)

    def terminal?
      printed? || failed? || canceled?
    end
  end
end
