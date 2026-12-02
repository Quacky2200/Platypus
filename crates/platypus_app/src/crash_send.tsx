// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

// The crash dialog's "Send report" (`crash_dialog.rs` puts it before the dialog when the game has a
// `crashReports.url`): the report as JSON, posted to that URL. Only ever on the player's click.

async function sendReport(done: (ok: boolean) => void): Promise<void> {
  try {
    const res = await fetch(UPLOAD_URL, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ game: GAME, reason: REASON, report: DETAILS }),
      signal: AbortSignal.timeout(15000),
    });
    done(res.ok);
  } catch (e) {
    done(false);
  }
}
