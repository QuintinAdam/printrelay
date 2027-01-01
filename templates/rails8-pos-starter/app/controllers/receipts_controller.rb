# frozen_string_literal: true

class ReceiptsController < ApplicationController
  # POST /receipts/:id/print
  def print
    station = PrintRelay::Station.active.for_account(current_account).find(params[:station_id])
    receipt_bytes = build_escpos_receipt(params[:id])

    job = PrintRelay.enqueue_raw(
      station: station,
      title: "Receipt ##{params[:id]}",
      role: "receipt",
      bytes: receipt_bytes
    )

    render json: { ok: true, job_id: job.id }, status: :created
  end

  # POST /receipts/open_drawer
  def open_drawer
    station = PrintRelay::Station.active.for_account(current_account).find(params[:station_id])
    PrintRelay.kick_drawer(station: station, pulse: :pin2)

    head :no_content
  end

  private

  def build_escpos_receipt(reference)
    # ESC @ (init), text, LF LF LF, GS V 0 (full cut)
    "\x1B@Receipt ##{reference}\nThank you!\n\n\n\x1DV\x00".b
  end
end
