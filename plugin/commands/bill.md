---
description: Explain your RemixCloud usage and invoices in plain words
argument-hint: "[month or question, optional]"
---

Explain the person's RemixCloud costs in plain words. Question or month, if
any: $ARGUMENTS

1. Call `usage` and `list_invoices`. If either answers `not_available`, give
   the person the link it returns.
2. Reply briefly:
   - **This month so far:** the total in euros, without VAT, then the apps
     that cost the most, each with what it is ("the database main").
   - **Limits:** anything close to its limit.
   - **Invoices:** the last invoice, whether it is paid, and the next charge
     with its date.
3. Say that prices are monthly, billed by the hour for what runs, so an app
   that ran part of the month costs part of its price.
4. If they ask how to spend less, suggest concrete steps (a smaller size, a
   server they no longer need) with the saving from `plan_app`, and change
   nothing without their yes.

If anything on a bill looks wrong, help them write to hello@remixcloud.com.
