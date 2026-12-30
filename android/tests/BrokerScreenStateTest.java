package dev.teamy.broker.dummy;

public final class BrokerScreenStateTest {
    public static void main(String[] args) {
        // 1. Unpaired launch lands automatically on SERVER_BROWSER with no Back-to-connected escape.
        BrokerScreenState unpaired = new BrokerScreenState();
        assertScreen(unpaired.screen(false, false), BrokerScreenState.Screen.SERVER_BROWSER, "unpaired launch");
        assertFalse(unpaired.canReturnToConnected(false, false), "unpaired cannot return to connected");
        assertFalse(unpaired.onBackPressed(false, false), "unpaired back should not be consumed");
        assertFalse(
            unpaired.consumeAutoConnect(true, false, true, true, false, "Stopped", false, false),
            "unpaired must never auto-connect"
        );

        // 2. Paired & configured launch lands cleanly on CONNECTED_APPROVALS and auto-connects once ready.
        BrokerScreenState pairedLaunch = new BrokerScreenState();
        assertScreen(pairedLaunch.screen(true, false), BrokerScreenState.Screen.CONNECTED_APPROVALS, "paired launch");
        // Config not loaded yet -> wait without consuming auto-connect attempt.
        assertFalse(
            pairedLaunch.consumeAutoConnect(true, true, false, true, false, "Stopped", false, false),
            "must wait for config before auto-connect"
        );
        assertFalse(pairedLaunch.isAutoConnectAttempted(), "config-wait must not consume auto-connect");
        // Notifications not enabled yet -> wait without consuming auto-connect attempt.
        assertFalse(
            pairedLaunch.consumeAutoConnect(true, true, true, false, false, "Stopped", false, false),
            "must wait for notifications before auto-connect"
        );
        assertFalse(pairedLaunch.isAutoConnectAttempted(), "notification-wait must not consume auto-connect");
        // Once foreground + paired + configured + notifications ready -> auto-connect fires exactly once.
        assertTrue(
            pairedLaunch.consumeAutoConnect(true, true, true, true, false, "Stopped", false, false),
            "paired launch must auto-connect once prerequisites are ready"
        );
        assertTrue(pairedLaunch.isAutoConnectAttempted(), "auto-connect attempt recorded");
        assertFalse(
            pairedLaunch.consumeAutoConnect(true, true, true, true, false, "Stopped", false, false),
            "auto-connect must not loop after already attempted"
        );

        // 3. Explicit navigation to Server Browser and back (button or Android Back).
        pairedLaunch.openServerBrowser();
        assertScreen(pairedLaunch.screen(true, false), BrokerScreenState.Screen.SERVER_BROWSER, "opened server browser");
        assertTrue(pairedLaunch.canReturnToConnected(true, false), "paired idle can return from server browser");
        assertTrue(
            pairedLaunch.showPendingBannerInServerBrowser(true, false, true),
            "pending banner shown when approval arrives in server browser"
        );
        assertFalse(
            pairedLaunch.showPendingBannerInServerBrowser(true, false, false),
            "no pending banner when idle in server browser"
        );
        assertTrue(pairedLaunch.onBackPressed(true, false), "Back returns from server browser to connected view");
        assertScreen(pairedLaunch.screen(true, false), BrokerScreenState.Screen.CONNECTED_APPROVALS, "returned via Back");
        assertFalse(pairedLaunch.onBackPressed(true, false), "Back on connected view exits normally");

        // 4. Active pairing forces SERVER_BROWSER and disables Back until pairing ends.
        assertScreen(pairedLaunch.screen(true, true), BrokerScreenState.Screen.SERVER_BROWSER, "pairing forces server browser");
        assertFalse(pairedLaunch.canReturnToConnected(true, true), "cannot back out mid-pairing");
        assertFalse(pairedLaunch.onBackPressed(true, true), "Back not consumed mid-pairing");

        // 5. Manual disconnect suppresses auto-connect; manual reconnect resumes and returns to connected view.
        BrokerScreenState manual = new BrokerScreenState();
        manual.onManualDisconnect();
        assertTrue(manual.isManuallyDisconnected(), "manual disconnect flag set");
        assertFalse(
            manual.consumeAutoConnect(true, true, true, true, false, "Stopped", false, false),
            "manual disconnect must suppress auto-connect"
        );
        // Even if a transient render sees serviceRunning before onDestroy completes, manual disconnect stays set.
        manual.observeServiceState(true, "Connected · paired desktop");
        assertTrue(manual.isManuallyDisconnected(), "transient running service must not clear manual disconnect");
        manual.openServerBrowser();
        manual.onManualConnectRequested(true, false);
        assertFalse(manual.isManuallyDisconnected(), "manual connect clears disconnect flag");
        assertScreen(manual.screen(true, false), BrokerScreenState.Screen.CONNECTED_APPROVALS, "connect returns to approvals");

        // 6. Launch when service is already running does not restart if user stops it from notification shade.
        BrokerScreenState alreadyRunning = new BrokerScreenState();
        assertFalse(
            alreadyRunning.consumeAutoConnect(true, true, true, true, true, "Connected · paired desktop", false, false),
            "running service needs no auto-connect"
        );
        assertTrue(alreadyRunning.isAutoConnectAttempted(), "running approval service marks session active");
        assertFalse(
            alreadyRunning.consumeAutoConnect(true, true, true, true, false, "Stopped", false, false),
            "stopping from notification shade must not trigger auto-restart loop"
        );

        // 7. Enrollment completion waits for temporary pairing service teardown, then auto-connects once.
        BrokerScreenState enrolled = new BrokerScreenState();
        enrolled.openServerBrowser();
        enrolled.onPairingEnrolled();
        assertScreen(enrolled.screen(true, false), BrokerScreenState.Screen.CONNECTED_APPROVALS, "enrolled lands on connected view");
        // While temporary pairing foreground service is tearing down, do NOT mark auto-connect consumed.
        assertFalse(
            enrolled.consumeAutoConnect(true, true, true, true, true, "Pairing connection", false, false),
            "wait for temporary pairing foreground service teardown"
        );
        assertFalse(enrolled.isAutoConnectAttempted(), "pairing teardown must not consume auto-connect");
        // Once pairing service exits, real approval connection starts automatically.
        assertTrue(
            enrolled.consumeAutoConnect(true, true, true, true, false, "Stopped", false, false),
            "post-enrollment auto-connect starts approval connection cleanly"
        );

        // 8. Connect deep link opens Server Browser; ordinary notification tap returns to Connected Approvals.
        BrokerScreenState intents = new BrokerScreenState();
        intents.onConnectDeepLinkHandled();
        assertScreen(intents.screen(true, false), BrokerScreenState.Screen.SERVER_BROWSER, "deep link opens server browser");
        intents.onOrdinaryIntent(true, false);
        assertScreen(intents.screen(true, false), BrokerScreenState.Screen.CONNECTED_APPROVALS, "notification tap returns to approvals");

        // 9. Forgetting identity returns cleanly to Server Browser and re-arms future enrollment.
        BrokerScreenState forgotten = new BrokerScreenState();
        forgotten.onManualDisconnect();
        forgotten.onIdentityForgotten();
        assertScreen(forgotten.screen(false, false), BrokerScreenState.Screen.SERVER_BROWSER, "forgotten lands on setup");
        assertFalse(forgotten.isManuallyDisconnected(), "forget clears manual disconnect");
        assertFalse(forgotten.isAutoConnectAttempted(), "forget clears auto-connect latch");

        // 10. Auto-connect never starts while operator is intentionally inside Server Browser.
        BrokerScreenState browsingBeforeConnect = new BrokerScreenState();
        browsingBeforeConnect.openServerBrowser();
        assertFalse(
            browsingBeforeConnect.consumeAutoConnect(true, true, true, true, false, "Stopped", false, false),
            "do not auto-connect behind operator while in server browser"
        );
        assertTrue(browsingBeforeConnect.returnToConnected(true, false), "returning to approvals succeeds");
        assertTrue(
            browsingBeforeConnect.consumeAutoConnect(true, true, true, true, false, "Stopped", false, false),
            "returning to approvals allows pending auto-connect"
        );

        System.out.println("BrokerScreenStateTest passed");
    }

    private static void assertScreen(
        BrokerScreenState.Screen actual,
        BrokerScreenState.Screen expected,
        String context
    ) {
        if (actual != expected) {
            throw new AssertionError(context + ": expected " + expected + ", got " + actual);
        }
    }

    private static void assertTrue(boolean condition, String message) {
        if (!condition) {
            throw new AssertionError(message);
        }
    }

    private static void assertFalse(boolean condition, String message) {
        if (condition) {
            throw new AssertionError(message);
        }
    }
}
