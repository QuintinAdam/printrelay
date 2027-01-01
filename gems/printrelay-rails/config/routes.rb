# frozen_string_literal: true

PrintRelay::Engine.routes.draw do
  namespace :api, defaults: { format: :json } do
    namespace :hardware do
      namespace :v1 do
        post "pair", to: "pairings#create"
        post "heartbeat", to: "heartbeats#create"
        get "jobs/next", to: "jobs#next"
        post "jobs/:id/status", to: "jobs#update_status"
        delete "station", to: "stations#destroy"
        patch "station/printers", to: "stations#update_printers"
        post "diagnostics", to: "diagnostics#create"
        post "crashes", to: "crashes#create"
      end
    end
  end

  namespace :admin do
    resources :stations, only: %i[index destroy] do
      collection do
        post :pairing_code
      end
      member do
        post :test_print
      end
    end
    root to: "stations#index"
  end
end
