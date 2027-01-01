# frozen_string_literal: true

module PrintRelay
  class ApplicationRecord < ActiveRecord::Base
    self.abstract_class = true

    before_create :assign_uuid_id

    private

    def assign_uuid_id
      self.id = SecureRandom.uuid if id.blank?
    end
  end
end
