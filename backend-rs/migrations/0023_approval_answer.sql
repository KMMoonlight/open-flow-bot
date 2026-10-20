-- Free-form answer for ask_user clarifications. Approvals for tools use the
-- existing decision column; clarifications store the user's reply here.
ALTER TABLE approvals ADD COLUMN answer TEXT;
