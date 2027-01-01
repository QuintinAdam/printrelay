# frozen_string_literal: true

module PrintRelay
  class ApplicationController < ActionController::Base
    protect_from_forgery with: :exception
  end
end
