package dev.teamy.broker.dummy;

/**
 * Pure screen-navigation and auto-connect state machine for {@link BrokerActivity}.
 *
 * Keeps the connected main view calm and focused on active approvals while moving server setup,
 * pairing, hardware co-signer inspection, and identity replacement behind an explicit Server
 * Browser view that paired operators enter intentionally and back out of cleanly.
 */
final class BrokerScreenState {
    enum Screen {
        /** Focused approvals view shown when paired and not browsing/changing server setup. */
        CONNECTED_APPROVALS,
        /** Explicit server browser / setup & pairing view (also the automatic landing screen when unpaired). */
        SERVER_BROWSER
    }

    private boolean serverBrowserOpen;
    private boolean manuallyDisconnected;
    private boolean autoConnectAttempted;

    /** Resolves which screen must be rendered for the current pairing and navigation state. */
    Screen screen(boolean paired, boolean pairingActive) {
        if (!paired || pairingActive) {
            return Screen.SERVER_BROWSER;
        }
        return serverBrowserOpen ? Screen.SERVER_BROWSER : Screen.CONNECTED_APPROVALS;
    }

    /** Returns true when a Back action can return from Server Browser to Connected Approvals. */
    boolean canReturnToConnected(boolean paired, boolean pairingActive) {
        return paired && !pairingActive;
    }

    /** Explicitly opens the Server Browser / Setup screen. */
    void openServerBrowser() {
        serverBrowserOpen = true;
    }

    /**
     * Returns from Server Browser to Connected Approvals when allowed.
     *
     * @return {@code true} if the view transitioned back to {@link Screen#CONNECTED_APPROVALS}.
     */
    boolean returnToConnected(boolean paired, boolean pairingActive) {
        if (!canReturnToConnected(paired, pairingActive) || !serverBrowserOpen) {
            return false;
        }
        serverBrowserOpen = false;
        return true;
    }

    /** Handles Android Back navigation; returns {@code true} when consumed to leave Server Browser. */
    boolean onBackPressed(boolean paired, boolean pairingActive) {
        return returnToConnected(paired, pairingActive);
    }

    /** Routes {@code teamy-broker-connect://} deep links to Server Browser so setup feedback is visible. */
    void onConnectDeepLinkHandled() {
        serverBrowserOpen = true;
    }

    /**
     * Returns to Connected Approvals on an ordinary launcher or approval-notification tap when
     * paired and not mid-pairing.
     */
    void onOrdinaryIntent(boolean paired, boolean pairingActive) {
        if (canReturnToConnected(paired, pairingActive)) {
            serverBrowserOpen = false;
        }
    }

    /** Records an explicit operator disconnect so auto-connect never fights manual control. */
    void onManualDisconnect() {
        manuallyDisconnected = true;
        autoConnectAttempted = true;
    }

    /** Records an explicit operator connect request and returns to Connected Approvals when paired. */
    void onManualConnectRequested(boolean paired, boolean pairingActive) {
        manuallyDisconnected = false;
        autoConnectAttempted = true;
        if (canReturnToConnected(paired, pairingActive)) {
            serverBrowserOpen = false;
        }
    }

    /** Transitions cleanly into Connected Approvals and arms one auto-connect after enrollment succeeds. */
    void onPairingEnrolled() {
        serverBrowserOpen = false;
        manuallyDisconnected = false;
        autoConnectAttempted = false;
    }

    /** Resets state onto Server Browser / Setup after forgetting the paired phone identity. */
    void onIdentityForgotten() {
        serverBrowserOpen = true;
        manuallyDisconnected = false;
        autoConnectAttempted = false;
    }

    /**
     * Observes whether a real approval connection (excluding the temporary pairing foreground lease)
     * is already running so later notification-shade Stop actions are not overridden by auto-connect.
     */
    void observeServiceState(boolean serviceRunning, String serviceStatus) {
        if (isApprovalServiceRunning(serviceRunning, serviceStatus)) {
            autoConnectAttempted = true;
        }
    }

    static boolean isApprovalServiceRunning(boolean serviceRunning, String serviceStatus) {
        return serviceRunning && !"Pairing connection".equals(serviceStatus);
    }

    /**
     * Returns {@code true} at most once per launch/enrollment when all prerequisites for starting
     * the approval connection automatically on launch are met.
     */
    boolean consumeAutoConnect(
        boolean foreground,
        boolean paired,
        boolean configPresent,
        boolean notificationsReady,
        boolean serviceRunning,
        String serviceStatus,
        boolean pairingActive,
        boolean busy
    ) {
        observeServiceState(serviceRunning, serviceStatus);
        boolean shouldStart = foreground
            && paired
            && configPresent
            && notificationsReady
            && !serviceRunning
            && !pairingActive
            && !busy
            && !manuallyDisconnected
            && !autoConnectAttempted
            && screen(paired, pairingActive) == Screen.CONNECTED_APPROVALS;
        if (shouldStart) {
            autoConnectAttempted = true;
        }
        return shouldStart;
    }

    /** Shows a jump-back banner in Server Browser if a live approval arrives while browsing servers. */
    boolean showPendingBannerInServerBrowser(
        boolean paired,
        boolean pairingActive,
        boolean pendingAvailable
    ) {
        return screen(paired, pairingActive) == Screen.SERVER_BROWSER && pendingAvailable;
    }

    boolean isManuallyDisconnected() {
        return manuallyDisconnected;
    }

    boolean isAutoConnectAttempted() {
        return autoConnectAttempted;
    }
}
