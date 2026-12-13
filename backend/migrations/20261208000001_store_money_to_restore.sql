-- A purchase reinstated while its server was taking its rewards back (the revocation was
-- offered to the addon but not yet confirmed): the DarkRP money the fulfillment delivered,
-- at most which the addon's late report of money it took back is delivered again, once.
-- NULL when no such report is awaited. See `Receipt::reinstate` and
-- `Fulfillment::restore_money`.
ALTER TABLE store_fulfillments ADD COLUMN money_to_restore BIGINT CHECK (money_to_restore > 0);
