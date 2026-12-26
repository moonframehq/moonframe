//! The synthetic mail the capture views show, as a server would deliver it.

/// An ordinary message, for the Inbox.
pub(super) const REVIEW: &str = concat!(
    "From: Mira Lane <mira@example.net>\r\n",
    "To: studio@example.net\r\n",
    "Subject: Thursday studio review\r\n",
    "Date: Wed, 4 Nov 2026 10:15:00 +0000\r\n",
    "\r\n",
    "Can we review the revised drawings on Thursday morning?\r\n",
);

/// Passes every sender check.
pub(super) const RECEIPT: &str = concat!(
    "Return-Path: <bounce@stripe.com>\r\n",
    "Authentication-Results: in2-smtp.messagingengine.com;\r\n",
    "    dmarc=pass (p=reject sp=reject dis=none) header.from=stripe.com;\r\n",
    "    dkim=pass header.d=stripe.com header.s=2024q3;\r\n",
    "    spf=pass smtp.mailfrom=bounce@stripe.com client-ip=54.240.14.92;\r\n",
    "    bimi=pass header.d=stripe.com\r\n",
    "Received: from a14-92.smtp-out.stripe.com (a14-92.smtp-out.stripe.com [54.240.14.92])\r\n",
    "    by in2-smtp.messagingengine.com (Postfix) with ESMTPS (TLSv1.3 TLS_AES_256_GCM_SHA384);\r\n",
    "    Mon, 30 Nov 2026 09:14:02 +0000\r\n",
    "DKIM-Signature: v=1; a=rsa-sha256; d=stripe.com; s=2024q3; b=Q7mK...\r\n",
    "From: Stripe Billing <billing@stripe.com>\r\n",
    "To: you@example.com\r\n",
    "Subject: Receipt for Invoice #INV-2026-8419 ($48.00)\r\n",
    "Date: Mon, 30 Nov 2026 09:14:01 +0000\r\n",
    "Content-Type: text/html; charset=utf-8\r\n\r\n",
    "<p>Hi Alex,</p><p>Thanks for your payment of <b>$48.00</b> for November API usage. Your receipt is archived in your billing portal.</p>",
    "<p>View invoice: <a href=\"https://dashboard.stripe.com/invoices/inv_8419\">https://dashboard.stripe.com/invoices/inv_8419</a></p>",
    "<img src=\"https://pixel.stripe.com/open.png\" width=\"1\" height=\"1\">\r\n",
);

/// Genuine, but SPF softens on the way through a mailing list.
pub(super) const LIST_POST: &str = concat!(
    "Return-Path: <design-guild-bounces@lists.example.org>\r\n",
    "Authentication-Results: in1-smtp.messagingengine.com;\r\n",
    "    dmarc=pass (p=quarantine) header.from=studio.example;\r\n",
    "    dkim=pass header.d=studio.example header.s=fm1;\r\n",
    "    spf=softfail smtp.mailfrom=design-guild-bounces@lists.example.org;\r\n",
    "    arc=pass (i=1)\r\n",
    "ARC-Seal: i=1; a=rsa-sha256; d=lists.example.org; s=arc2025; cv=pass; b=M92v...\r\n",
    "Received: from mx.lists.example.org (mx.lists.example.org [198.51.100.24])\r\n",
    "    by in1-smtp.messagingengine.com with ESMTPS (TLSv1.2 ECDHE-RSA-AES128-GCM);\r\n",
    "    Mon, 30 Nov 2026 08:42:02 +0000\r\n",
    "Received: from out3-smtp.studio.example (out3-smtp.studio.example [203.0.113.18])\r\n",
    "    by mx.lists.example.org with ESMTPS (TLSv1.3 TLS_AES_256_GCM_SHA384);\r\n",
    "    Mon, 30 Nov 2026 08:41:20 +0000\r\n",
    "List-Id: Design Guild <design-guild.lists.example.org>\r\n",
    "From: Nora Reed <nora@studio.example>\r\n",
    "To: design-guild@lists.example.org\r\n",
    "Subject: [Design Guild] Notes from Friday's typography critique\r\n",
    "Date: Mon, 30 Nov 2026 08:41:18 +0000\r\n\r\n",
    "Hey everyone,\r\n\r\nUploaded the revised kerning sheets and optical-sizing notes.\r\n",
);

/// Fails every check, with a link that hides where it goes.
pub(super) const PHISHING: &str = concat!(
    "Return-Path: <x88@vps-9914.unknown-host.example>\r\n",
    "Authentication-Results: in3-smtp.messagingengine.com;\r\n",
    "    dmarc=fail (p=reject) header.from=paypal.com;\r\n",
    "    dkim=fail (body hash did not verify) header.d=bulk-send.example;\r\n",
    "    spf=fail client-ip=185.220.101.44\r\n",
    "Received: from mail.paypal.com (vps-9914.unknown-host.example [185.220.101.44])\r\n",
    "    by in3-smtp.messagingengine.com with SMTP;\r\n",
    "    Mon, 30 Nov 2026 07:19:09 +0000\r\n",
    "Authentication-Results: mail.paypal.com; dmarc=pass; spf=pass\r\n",
    "From: PayPal Account Security <service@paypal.com>\r\n",
    "Reply-To: collect@drop-box.example\r\n",
    "To: you@example.com\r\n",
    "Subject: Urgent: Unusual login detected - verify within 2 hours\r\n",
    "Date: Mon, 30 Nov 2026 07:19:04 +0000\r\n",
    "Content-Type: text/html; charset=utf-8\r\n\r\n",
    "<p>Confirm immediately: <a href=\"https://paypa1-verify.example/login\">https://www.paypal.com/security/verify</a></p>\r\n",
    "<img src=\"https://track.drop-box.example/px.gif\" width=\"1\" height=\"1\">\r\n",
);

/// Sent to an address that only an account's pattern covers.
pub(super) const PULL_REQUEST: &str = concat!(
    "From: Clara Chen <clara@example.net>\r\n",
    "To: github@example.org, carol@example.net\r\n",
    "Cc: ops@example.org, design@example.net\r\n",
    "Message-ID: <pr-review@example.net>\r\n",
    "Subject: Pull request #42 ready for review\r\n",
    "Date: Tue, 1 Dec 2026 09:30:00 +0000\r\n\r\n",
    "Could you take a look at the address pattern changes before we merge?\r\n",
);
