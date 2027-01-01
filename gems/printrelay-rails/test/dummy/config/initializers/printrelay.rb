# frozen_string_literal: true

PrintRelay.configure do |config|
  config.token_prefix = "prst_"
  config.handoff_prefix = "prhc_"
  config.transport = :actioncable
end
