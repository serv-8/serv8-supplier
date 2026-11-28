// SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
// SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
// SPDX-FileCopyrightText: Copyright Contributors to the Serv8:Supplier
// SPDX-License-Identifier: Apache-2.0

//! Pure domain logic for suppliers, customers and feedback.
//!
//! Three rules are encoded here because each is a business invariant that a
//! caller could otherwise miss:
//!
//! 1. A supplier credential is a **reference**, and this module never sees a
//!    credential value at all.
//! 2. A communication preference needs a lawful basis. Marketing consent is
//!    never inferred from a support interaction.
//! 3. Negative feedback is a failure the manager must see, not a closed ticket.
//!
//! See `DESIGN.md` section 5 and section 8.

use serv8::supplier::contracts::{Sentiment, SupplierState, SupportChannel};

/// Whether a supplier may take a new contract.
pub fn admits_new_contract(state: SupplierState) -> bool {
    matches!(state, SupplierState::Active)
}

/// Whether a support channel can open a vendor ticket without a per-message
/// approval.
///
/// Only the vendor API path with a pre-agreed contract qualifies. Email and a
/// portal both put a human-composed message in front of a third party, which is
/// an external communication and stays gated.
pub fn opens_without_per_message_approval(channel: SupportChannel) -> bool {
    matches!(channel, SupportChannel::Api)
}

/// Whether a communication preference may be stored.
///
/// The lawful basis is the condition. An empty or whitespace basis is refused,
/// and there is no default that supplies one.
pub fn preference_is_lawful(lawful_basis: &str) -> bool {
    !lawful_basis.trim().is_empty()
}

/// Whether a sentiment reading must be escalated to the responsible manager.
pub fn requires_escalation(sentiment: Sentiment) -> bool {
    matches!(sentiment, Sentiment::Negative)
}

/// Classify a numeric sentiment score into its reading.
///
/// The bands are stated rather than learned so the same score always reads the
/// same way, and so a threshold change is a visible edit.
pub fn classify_sentiment(score: f64) -> Sentiment {
    if score < -0.2 {
        Sentiment::Negative
    } else if score > 0.2 {
        Sentiment::Positive
    } else {
        Sentiment::Neutral
    }
}

/// Whether a vendor ticket may be opened.
///
/// A proposed ticket opens; an already-open one is updated instead, so a
/// duplicate bridge attempt does not open a second ticket.
pub fn should_open_vendor_ticket(current_state: Option<&str>) -> bool {
    match current_state {
        None | Some("proposed") => true,
        Some(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_active_supplier_takes_contracts() {
        assert!(admits_new_contract(SupplierState::Active));
        assert!(!admits_new_contract(SupplierState::Suspended));
        assert!(!admits_new_contract(SupplierState::Retired));
    }

    #[test]
    fn only_the_api_channel_skips_per_message_approval() {
        assert!(opens_without_per_message_approval(SupportChannel::Api));
        assert!(!opens_without_per_message_approval(SupportChannel::Email));
        assert!(!opens_without_per_message_approval(SupportChannel::Portal));
    }

    #[test]
    fn a_preference_without_a_basis_is_refused() {
        assert!(!preference_is_lawful(""));
        assert!(!preference_is_lawful("   "));
        assert!(preference_is_lawful("contractual necessity"));
    }

    #[test]
    fn a_negative_reading_escalates() {
        assert!(requires_escalation(Sentiment::Negative));
        assert!(!requires_escalation(Sentiment::Neutral));
        assert!(!requires_escalation(Sentiment::Positive));
    }

    #[test]
    fn sentiment_bands_are_stated_and_stable() {
        assert_eq!(classify_sentiment(-0.9), Sentiment::Negative);
        assert_eq!(classify_sentiment(0.0), Sentiment::Neutral);
        assert_eq!(classify_sentiment(0.9), Sentiment::Positive);
    }

    #[test]
    fn a_duplicate_bridge_does_not_open_a_second_ticket() {
        assert!(should_open_vendor_ticket(None));
        assert!(should_open_vendor_ticket(Some("proposed")));
        assert!(!should_open_vendor_ticket(Some("opened")));
        assert!(!should_open_vendor_ticket(Some("closed")));
    }
}
