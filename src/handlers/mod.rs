pub mod client;
pub mod developer;

use actix_web::web;

/// Register all routes on the given `ServiceConfig`.
pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg
        // developer routes
        .service(developer::create_plan)
        .service(developer::list_plans)
        .service(developer::update_plan)
        .service(developer::delete_plan)
        .service(developer::get_analytics)
        .service(developer::list_clients)
        // client routes
        .service(client::list_available_plans)
        .service(client::subscribe)
        .service(client::list_subscriptions)
        .service(client::cancel_subscription)
        .service(client::payment_history);
}
