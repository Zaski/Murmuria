-- Early runs name the Claude plan by its old name, which 0033 took for a provider paid by use: nothing was charged.
UPDATE runs SET provider = 'claude', paid_usd = 0 WHERE provider = 'claude-code';
