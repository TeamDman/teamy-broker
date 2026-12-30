package dev.teamy.broker.dummy;

import android.Manifest;
import android.app.Activity;
import android.app.Dialog;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.PersistableBundle;
import android.os.SystemClock;
import android.text.Editable;
import android.text.InputFilter;
import android.text.InputType;
import android.text.TextWatcher;
import android.text.method.PasswordTransformationMethod;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;
import android.view.autofill.AutofillManager;
import android.view.inputmethod.EditorInfo;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.Switch;
import android.widget.TextView;
import android.widget.Toast;
import java.util.List;
import java.util.Objects;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Native request decisions/input and separately permissioned persistent relationship management. */
public final class BrokerActivity extends Activity {
    private static final int BG_CANVAS = Color.rgb(243, 246, 250);
    private static final int CARD_BORDER = Color.rgb(220, 227, 238);
    private static final int TEXT_PRIMARY = Color.rgb(22, 34, 53);
    private static final int TEXT_MUTED = Color.rgb(82, 96, 117);
    private static final int ACCENT_BLUE = Color.rgb(37, 99, 235);
    private static final int ACCENT_BLUE_SOFT = Color.rgb(219, 234, 254);
    private static final int ACCENT_BLUE_TEXT = Color.rgb(30, 64, 175);
    private static final int ACCENT_EMERALD = Color.rgb(5, 150, 105);
    private static final int ACCENT_EMERALD_SOFT = Color.rgb(220, 252, 231);
    private static final int ACCENT_EMERALD_TEXT = Color.rgb(22, 101, 52);
    private static final int ACCENT_AMBER_BG = Color.rgb(254, 243, 199);
    private static final int ACCENT_AMBER_BORDER = Color.rgb(217, 119, 6);
    private static final int ACCENT_AMBER_TEXT = Color.rgb(146, 64, 14);
    private static final int ACCENT_INDIGO_BG = Color.rgb(224, 231, 255);
    private static final int ACCENT_INDIGO_TEXT = Color.rgb(55, 48, 163);
    private static final int DANGER_BG = Color.rgb(254, 226, 226);
    private static final int DANGER_BORDER = Color.rgb(220, 38, 38);
    private static final int DANGER_TEXT = Color.rgb(153, 27, 27);
    private static final int NEUTRAL_BG = Color.rgb(232, 238, 247);
    private static final int COSIGN_CARD_BG = Color.rgb(255, 248, 232);
    private static final long SERVICE_STARTUP_GRACE_MS = 2000L;

    private final ExecutorService actor = Executors.newSingleThreadExecutor();
    private final Handler ui = new Handler(Looper.getMainLooper());
    private final BrokerScreenState screenState = new BrokerScreenState();

    private float density;
    private ScrollView scroll;
    private LinearLayout connectedView, serverBrowserView;
    private LinearLayout notificationBanner, serverBrowserNotificationBanner, pendingApprovalBanner, preferredServerCard;
    private LinearLayout approvalCard, requestTimingRow, requestRowsContainer, durationRow, actionRow;
    private LinearLayout pfxContainer, supplyHelperRow, bottomDock, connectedDockRow, serverBrowserDockRow;
    private LinearLayout setupCard, manualFieldsContainer, comparisonCard, comparisonButtonRow;

    private TextView statusPill, statusDetail;
    private TextView pendingApprovalBannerText, serverBrowserTopBack, serverBrowserTitle, serverBrowserStatusPill, serverBrowserStatusDetail;
    private TextView preferredServerBadge, preferredServerDetail;
    private TextView requestBadge, requestCountdown, requestStarted, requestExtensionBadge, requestIdleTitle, requestIdle, durationHint, pfxStatusNote, approvalFootnote;
    private TextView step1Badge, configStatus, pairingHeadline, comparisonCodeView, cosignerInfo;

    private Button serversButton, connectionToggle, settingsButton, backToApprovalsButton, serverSettingsButton;
    private Button preferredServerPrimaryBtn, preferredServerDisconnectBtn;
    private Button manualToggle, pfxToggle, pastePfx, openOnePassword, pasteSecret;
    private Button pair, replace, match, reject, approve, extendTimeout, deny, cancel, send, autofill, copyCosignerSpki;
    private EditText input, pfxInput, connectionStringInput;

    private volatile String cachedCosignerSpki;
    private volatile boolean configPresent;
    private BrokerScreenState.Screen lastRenderedScreen;
    private long connectingStartedAtMs;
    private boolean manualExpanded;
    private boolean pfxExpandedByUser;
    private boolean accountRevealed;
    private boolean alwaysBlockScreenshots;
    private boolean flagSecureApplied;
    private Dialog settingsSheet;
    private String installedAppVersion = "";
    private long installedAppCode;
    private boolean installedPrivateRelease;
    private String renderedRequestKey = "";
    private String lastPairingFeedback = "";
    private boolean lastPairingFeedbackIsError;

    private KeyboardViewport viewport;
    private String inputRequest;
    private ApprovalDuration selectedDuration = ApprovalDuration.ONCE_15M;
    private long renderedDurationCap = -1L;
    private String renderedDurationTier = "";
    private volatile PairingClient pairing;
    private boolean foreground, busy;
    private int generation;
    private String selected;
    private ApprovalNotifications notifications;
    private String lastPairingTiming = "Pairing timing: unavailable";
    private long creationCount;
    private volatile PairingDiagnostics.Stage pairingStage = PairingDiagnostics.Stage.NONE;
    private volatile PairingDiagnostics.Close lastPairingClose = PairingDiagnostics.Close.NONE;

    private void stage(PairingDiagnostics.Stage value) {
        pairingStage = value;
        getSharedPreferences("safe_pairing_diagnostics", MODE_PRIVATE)
            .edit()
            .putBoolean("active", value != PairingDiagnostics.Stage.NONE && value != PairingDiagnostics.Stage.CLOSED)
            .apply();
    }

    private void closeReason(PairingDiagnostics.Close reason) {
        lastPairingClose = reason;
        stage(PairingDiagnostics.Stage.CLOSED);
        getSharedPreferences("safe_pairing_diagnostics", MODE_PRIVATE)
            .edit()
            .putString("close", reason.name())
            .apply();
    }

    private void lifecycle() {
        android.util.Log.i(
            "BrokerLifecycle",
            PairingDiagnostics.format(creationCount, pairingStage, lastPairingClose).replace('\n', ' ')
        );
    }

    private final Runnable refresh = new Runnable() {
        public void run() {
            render();
            if (foreground) {
                long delay = PhoneService.snapshot().pending != null ? 250L : 500L;
                ui.postDelayed(this, delay);
            }
        }
    };

    @Override
    public void onCreate(Bundle ignored) {
        super.onCreate(null);
        notifications = new ApprovalNotifications(this);
        density = getResources().getDisplayMetrics().density;
        alwaysBlockScreenshots = getSharedPreferences(ScreenCapturePolicy.PREFS_NAME, MODE_PRIVATE)
            .getBoolean(ScreenCapturePolicy.KEY_ALWAYS_SECURE, false);

        SharedPreferences diagnosticPrefs = getSharedPreferences("safe_pairing_diagnostics", MODE_PRIVATE);
        long prior = diagnosticPrefs.getLong("creations", 0);
        creationCount = prior == Long.MAX_VALUE ? prior : Math.max(0, prior) + 1;
        lastPairingClose = diagnosticPrefs.getBoolean("active", false)
            ? PairingDiagnostics.Close.PROCESS_RECREATED
            : PairingDiagnostics.parseClose(diagnosticPrefs.getString("close", "NONE"));
        diagnosticPrefs.edit()
            .putLong("creations", creationCount)
            .putBoolean("active", false)
            .putString("close", lastPairingClose.name())
            .apply();
        lifecycle();

        PackageInfo installed;
        try {
            installed = getPackageManager().getPackageInfo(getPackageName(), 0);
        } catch (PackageManager.NameNotFoundException impossible) {
            throw new IllegalStateException(impossible);
        }
        installedAppVersion = installed.versionName;
        installedAppCode = installed.getLongVersionCode();
        installedPrivateRelease = "dev.teamy.broker.release".equals(getPackageName())
            && (installed.applicationInfo.flags & ApplicationInfo.FLAG_DEBUGGABLE) == 0;

        LinearLayout shell = new LinearLayout(this);
        shell.setOrientation(LinearLayout.VERTICAL);
        shell.setBackgroundColor(BG_CANVAS);

        scroll = new ScrollView(this);
        scroll.setBackgroundColor(BG_CANVAS);
        scroll.setFillViewport(true);
        scroll.setClipToPadding(false);
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(BG_CANVAS);
        int outerPad = dp(16);
        root.setPadding(outerPad, dp(16), outerPad, dp(24));
        scroll.addView(root);
        shell.addView(scroll, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f
        ));

        bottomDock = buildBottomDock();
        shell.addView(bottomDock, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
        ));
        viewport = KeyboardViewport.install(this, shell, scroll, bottomDock);

        connectedView = new LinearLayout(this);
        connectedView.setOrientation(LinearLayout.VERTICAL);
        root.addView(connectedView, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
        ));
        buildConnectedHeaderCard(connectedView, installedAppVersion, installedPrivateRelease);
        buildApprovalCard(connectedView);

        serverBrowserView = new LinearLayout(this);
        serverBrowserView.setOrientation(LinearLayout.VERTICAL);
        root.addView(serverBrowserView, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
        ));
        buildServerBrowserView(serverBrowserView, installedAppVersion, installedPrivateRelease);

        handleDeepLink(getIntent(), false);
        loadInitialConfigState();
        loadCosignerIdentity();
        render();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        handleDeepLink(intent, true);
        render();
    }

    @SuppressWarnings("deprecation")
    @Override
    public void onBackPressed() {
        if (screenState.onBackPressed(PhoneIdentity.paired(this), pairing != null)) {
            render();
            return;
        }
        super.onBackPressed();
    }

    private void openServerBrowserView() {
        screenState.openServerBrowser();
        render();
    }

    private void returnToConnectedView() {
        if (screenState.returnToConnected(PhoneIdentity.paired(this), pairing != null)) {
            render();
        }
    }

    private LinearLayout buildNotificationBanner() {
        LinearLayout banner = new LinearLayout(this);
        banner.setOrientation(LinearLayout.VERTICAL);
        banner.setPadding(dp(12), dp(10), dp(12), dp(10));
        banner.setBackground(roundedBox(ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, 1, 12));
        TextView bannerText = label(
            "Notifications are disabled. Enable them so approval requests and the background connection stay active.",
            13, ACCENT_AMBER_TEXT, false
        );
        banner.addView(bannerText);
        Button enableBannerBtn = styledButton(
            "Enable Notifications", ACCENT_AMBER_BORDER, Color.WHITE, 0, () -> notifications.enable()
        );
        LinearLayout.LayoutParams bannerBtnParams = new LinearLayout.LayoutParams(-1, -2);
        bannerBtnParams.setMargins(0, dp(8), 0, 0);
        banner.addView(enableBannerBtn, bannerBtnParams);
        banner.setVisibility(View.GONE);
        return banner;
    }

    private void buildConnectedHeaderCard(LinearLayout parent, String appVersion, boolean privateRelease) {
        LinearLayout card = card(parent);
        card.setPadding(dp(16), dp(14), dp(16), dp(14));

        LinearLayout topRow = horizontalRow();
        topRow.setGravity(Gravity.CENTER_VERTICAL);
        TextView brand = label("TEAMY BROKER", 12, ACCENT_BLUE, true);
        topRow.addView(brand, new LinearLayout.LayoutParams(0, -2, 1f));

        TextView versionBadge = pill(
            "v" + appVersion + (privateRelease ? " · PRIVATE RELEASE" : " · NO VAULT"),
            NEUTRAL_BG, CARD_BORDER, TEXT_MUTED
        );
        topRow.addView(versionBadge);
        card.addView(topRow);

        LinearLayout statusRow = horizontalRow();
        statusRow.setGravity(Gravity.CENTER_VERTICAL);
        statusRow.setPadding(0, dp(8), 0, 0);
        statusPill = pill("Connecting…", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT);
        statusRow.addView(statusPill);
        card.addView(statusRow);

        statusDetail = label("Connecting to paired desktop…", 13, TEXT_MUTED, false);
        statusDetail.setPadding(0, dp(6), 0, 0);
        card.addView(statusDetail);

        notificationBanner = buildNotificationBanner();
        LinearLayout.LayoutParams bannerParams = new LinearLayout.LayoutParams(-1, -2);
        bannerParams.setMargins(0, dp(10), 0, 0);
        card.addView(notificationBanner, bannerParams);
    }

    private LinearLayout buildBottomDock() {
        LinearLayout dock = new LinearLayout(this);
        dock.setOrientation(LinearLayout.VERTICAL);
        dock.setBackgroundColor(Color.WHITE);
        dock.setElevation(dp(6));

        View topRule = new View(this);
        topRule.setBackgroundColor(CARD_BORDER);
        dock.addView(topRule, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(1)));

        connectedDockRow = horizontalRow();
        connectedDockRow.setPadding(dp(12), dp(10), dp(12), dp(10));
        connectedDockRow.setGravity(Gravity.CENTER_VERTICAL);

        serversButton = styledButton(
            "Servers", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER, this::openServerBrowserView
        );
        serversButton.setTextSize(13);
        serversButton.setPadding(dp(8), dp(10), dp(8), dp(10));
        LinearLayout.LayoutParams serversParams = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        serversParams.setMargins(0, 0, dp(4), 0);
        connectedDockRow.addView(serversButton, serversParams);

        connectionToggle = styledButton(
            "Disconnect", DANGER_BG, DANGER_TEXT, DANGER_BORDER, this::toggleApprovalConnection
        );
        connectionToggle.setTextSize(13);
        connectionToggle.setPadding(dp(8), dp(10), dp(8), dp(10));
        LinearLayout.LayoutParams connParams = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1.15f);
        connParams.setMargins(dp(4), 0, dp(4), 0);
        connectedDockRow.addView(connectionToggle, connParams);

        settingsButton = styledButton(
            "Settings", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER, this::showSettingsSheet
        );
        settingsButton.setTextSize(13);
        settingsButton.setPadding(dp(8), dp(10), dp(8), dp(10));
        LinearLayout.LayoutParams settingsParams = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        settingsParams.setMargins(dp(4), 0, 0, 0);
        connectedDockRow.addView(settingsButton, settingsParams);

        dock.addView(connectedDockRow, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
        ));

        serverBrowserDockRow = horizontalRow();
        serverBrowserDockRow.setPadding(dp(12), dp(10), dp(12), dp(10));
        serverBrowserDockRow.setGravity(Gravity.CENTER_VERTICAL);
        serverBrowserDockRow.setVisibility(View.GONE);

        backToApprovalsButton = styledButton(
            "← Back to Approvals", ACCENT_BLUE, Color.WHITE, 0, this::returnToConnectedView
        );
        backToApprovalsButton.setTextSize(13);
        backToApprovalsButton.setPadding(dp(10), dp(10), dp(10), dp(10));
        LinearLayout.LayoutParams backParams = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1.35f);
        backParams.setMargins(0, 0, dp(8), 0);
        serverBrowserDockRow.addView(backToApprovalsButton, backParams);

        serverSettingsButton = styledButton(
            "Settings", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER, this::showSettingsSheet
        );
        serverSettingsButton.setTextSize(13);
        serverSettingsButton.setPadding(dp(10), dp(10), dp(10), dp(10));
        LinearLayout.LayoutParams serverSettingsParams = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        serverBrowserDockRow.addView(serverSettingsButton, serverSettingsParams);

        dock.addView(serverBrowserDockRow, new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT
        ));

        return dock;
    }

    private void buildApprovalCard(LinearLayout root) {
        approvalCard = card(root);

        LinearLayout headerRow = horizontalRow();
        headerRow.setGravity(Gravity.CENTER_VERTICAL);
        requestBadge = pill("READY", ACCENT_EMERALD_SOFT, ACCENT_EMERALD, ACCENT_EMERALD_TEXT);
        LinearLayout.LayoutParams badgeParams = new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        badgeParams.setMargins(0, 0, dp(8), 0);
        headerRow.addView(requestBadge, badgeParams);

        requestCountdown = pill("", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT);
        requestCountdown.setVisibility(View.GONE);
        headerRow.addView(requestCountdown);
        approvalCard.addView(headerRow);

        requestTimingRow = new LinearLayout(this);
        requestTimingRow.setOrientation(LinearLayout.VERTICAL);
        requestTimingRow.setPadding(0, dp(8), 0, dp(2));
        requestTimingRow.setVisibility(View.GONE);
        requestStarted = label("", 12, TEXT_MUTED, false);
        requestTimingRow.addView(requestStarted);
        requestExtensionBadge = pill("", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT);
        requestExtensionBadge.setVisibility(View.GONE);
        LinearLayout.LayoutParams extBadgeParams = new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT
        );
        extBadgeParams.setMargins(0, dp(5), 0, 0);
        requestTimingRow.addView(requestExtensionBadge, extBadgeParams);
        approvalCard.addView(requestTimingRow);

        requestIdleTitle = label("Connected & ready for desktop approvals", 17, TEXT_PRIMARY, true);
        requestIdleTitle.setPadding(0, dp(14), 0, dp(4));
        approvalCard.addView(requestIdleTitle);

        requestIdle = label(
            "New desktop credential, signing, and update co-sign requests appear here automatically.",
            14, TEXT_MUTED, false
        );
        requestIdle.setPadding(0, 0, 0, dp(4));
        approvalCard.addView(requestIdle);

        requestRowsContainer = new LinearLayout(this);
        requestRowsContainer.setOrientation(LinearLayout.VERTICAL);
        requestRowsContainer.setPadding(0, dp(10), 0, dp(4));
        requestRowsContainer.setVisibility(View.GONE);
        approvalCard.addView(requestRowsContainer);

        pfxToggle = styledButton(
            "▸ Supply / replace PFX Base64 (optional)", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            () -> {
                pfxExpandedByUser = !pfxExpandedByUser;
                render();
            }
        );
        pfxToggle.setVisibility(View.GONE);
        approvalCard.addView(pfxToggle, marginTopParams(6));

        pfxContainer = new LinearLayout(this);
        pfxContainer.setOrientation(LinearLayout.VERTICAL);
        pfxContainer.setVisibility(View.GONE);

        pfxStatusNote = label(
            "Paste encrypted PFX / PKCS#12 Base64 from mobile 1Password (staged encrypted on desktop after signing).",
            12, TEXT_MUTED, false
        );
        pfxStatusNote.setPadding(0, dp(6), 0, dp(4));
        pfxContainer.addView(pfxStatusNote);

        pfxInput = new EditText(this);
        pfxInput.setHint("Encrypted PFX / Keystore Base64");
        pfxInput.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS | InputType.TYPE_TEXT_FLAG_MULTI_LINE);
        pfxInput.setMaxLines(3);
        pfxInput.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
        pfxInput.setImeOptions(EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING);
        pfxInput.setSaveEnabled(false);
        pfxInput.setTypeface(Typeface.MONOSPACE);
        pfxInput.setFilters(new InputFilter[]{new InputFilter.LengthFilter(SigningSupplyInput.MAX_PFX_BASE64_BYTES)});
        styleInput(pfxInput);
        pfxContainer.addView(pfxInput, marginTopParams(4));
        viewport.watch(pfxInput);

        pastePfx = styledButton(
            "Paste PFX Base64 from Clipboard", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            this::pastePfxFromClipboard
        );
        pfxContainer.addView(pastePfx, marginTopParams(6));
        approvalCard.addView(pfxContainer, marginTopParams(2));

        input = new EditText(this);
        input.setHint("Credential value · stays on this request");
        input.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        input.setAutofillHints(View.AUTOFILL_HINT_PASSWORD);
        input.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_YES);
        input.setSaveEnabled(false);
        input.setSingleLine(true);
        input.setTransformationMethod(PasswordTransformationMethod.getInstance());
        input.setFilters(new InputFilter[]{new InputFilter.LengthFilter(4096)});
        styleInput(input);
        LinearLayout.LayoutParams inputParams = new LinearLayout.LayoutParams(-1, -2);
        inputParams.setMargins(0, dp(8), 0, dp(6));
        approvalCard.addView(input, inputParams);
        viewport.watch(input);

        TextWatcher captureWatcher = new TextWatcher() {
            @Override public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
            @Override public void onTextChanged(CharSequence s, int start, int before, int count) {}
            @Override public void afterTextChanged(Editable s) { syncScreenCaptureProtection(); }
        };
        input.addTextChangedListener(captureWatcher);
        pfxInput.addTextChangedListener(captureWatcher);

        supplyHelperRow = horizontalRow();
        openOnePassword = styledButton(
            "Open 1Password", ACCENT_BLUE_SOFT, ACCENT_BLUE_TEXT, ACCENT_BLUE,
            this::openOnePasswordApp
        );
        openOnePassword.setTextSize(13);
        openOnePassword.setPadding(dp(6), dp(10), dp(6), dp(10));
        autofill = styledButton(
            "Autofill", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            () -> getSystemService(AutofillManager.class).requestAutofill(input)
        );
        autofill.setTextSize(13);
        autofill.setPadding(dp(6), dp(10), dp(6), dp(10));
        pasteSecret = styledButton(
            "Paste", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            this::pasteSecretFromClipboard
        );
        pasteSecret.setTextSize(13);
        pasteSecret.setPadding(dp(6), dp(10), dp(6), dp(10));
        LinearLayout.LayoutParams thirdLeft = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1.35f);
        thirdLeft.setMargins(0, dp(4), dp(3), 0);
        LinearLayout.LayoutParams thirdMid = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 0.85f);
        thirdMid.setMargins(dp(3), dp(4), dp(3), 0);
        LinearLayout.LayoutParams thirdRight = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 0.8f);
        thirdRight.setMargins(dp(3), dp(4), 0, 0);
        supplyHelperRow.addView(openOnePassword, thirdLeft);
        supplyHelperRow.addView(autofill, thirdMid);
        supplyHelperRow.addView(pasteSecret, thirdRight);
        approvalCard.addView(supplyHelperRow, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));

        durationHint = label("", 13, TEXT_MUTED, false);
        durationHint.setPadding(0, dp(8), 0, dp(4));
        durationHint.setVisibility(View.GONE);
        approvalCard.addView(durationHint);

        durationRow = horizontalRow();
        durationRow.setVisibility(View.GONE);
        approvalCard.addView(durationRow);

        send = styledButton("Send Secret from Phone", ACCENT_EMERALD, Color.WHITE, 0, this::send);
        approvalCard.addView(send, marginTopParams(8));

        approve = styledButton(
            "Use Desktop 1Password", ACCENT_BLUE, Color.WHITE, 0,
            () -> submit("approve", selectedDuration)
        );
        approvalCard.addView(approve, marginTopParams(8));

        actionRow = horizontalRow();
        extendTimeout = styledButton(
            "+30s", ACCENT_BLUE_SOFT, ACCENT_BLUE_TEXT, ACCENT_BLUE,
            this::extendTimeout
        );
        extendTimeout.setPadding(dp(8), dp(12), dp(8), dp(12));
        deny = styledButton(
            "Deny", DANGER_BG, DANGER_TEXT, DANGER_BORDER,
            () -> submit("deny", null)
        );
        deny.setPadding(dp(8), dp(12), dp(8), dp(12));
        cancel = styledButton(
            "Cancel", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            () -> submit("cancel", null)
        );
        cancel.setPadding(dp(8), dp(12), dp(8), dp(12));
        LinearLayout.LayoutParams actionExt = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 0.9f);
        actionExt.setMargins(0, dp(8), dp(4), 0);
        LinearLayout.LayoutParams actionMid = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        actionMid.setMargins(dp(3), dp(8), dp(3), 0);
        LinearLayout.LayoutParams actionRight = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        actionRight.setMargins(dp(4), dp(8), 0, 0);
        actionRow.addView(extendTimeout, actionExt);
        actionRow.addView(deny, actionMid);
        actionRow.addView(cancel, actionRight);
        approvalCard.addView(actionRow, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));

        approvalFootnote = label(
            "Phone supply is always explicit. No automatic op:// lookup. Encrypted PFX blobs never store passphrases; passphrases are zeroized immediately after signing.",
            12, TEXT_MUTED, false
        );
        approvalFootnote.setPadding(0, dp(10), 0, 0);
        approvalFootnote.setVisibility(View.GONE);
        approvalCard.addView(approvalFootnote);
    }

    private void buildServerBrowserView(LinearLayout parent, String appVersion, boolean privateRelease) {
        // Active-approval return banner (shown if a request arrives while operator is in Servers / Setup)
        pendingApprovalBanner = new LinearLayout(this);
        pendingApprovalBanner.setOrientation(LinearLayout.HORIZONTAL);
        pendingApprovalBanner.setGravity(Gravity.CENTER_VERTICAL);
        pendingApprovalBanner.setPadding(dp(14), dp(12), dp(14), dp(12));
        pendingApprovalBanner.setBackground(roundedBox(ACCENT_BLUE_SOFT, ACCENT_BLUE, 2, 14));
        pendingApprovalBanner.setOnClickListener(v -> returnToConnectedView());
        pendingApprovalBannerText = label("Pending desktop approval — Tap to review", 14, ACCENT_BLUE_TEXT, true);
        pendingApprovalBanner.addView(pendingApprovalBannerText, new LinearLayout.LayoutParams(0, -2, 1f));
        pendingApprovalBanner.addView(pill("Review →", ACCENT_BLUE, 0, Color.WHITE));
        pendingApprovalBanner.setVisibility(View.GONE);
        LinearLayout.LayoutParams pendingBannerParams = new LinearLayout.LayoutParams(-1, -2);
        pendingBannerParams.setMargins(0, dp(4), 0, dp(8));
        parent.addView(pendingApprovalBanner, pendingBannerParams);

        // Server Browser Header Card
        LinearLayout headerCard = card(parent);
        LinearLayout topRow = horizontalRow();
        topRow.setGravity(Gravity.CENTER_VERTICAL);

        serverBrowserTopBack = pill("← Back", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT);
        serverBrowserTopBack.setPadding(dp(12), dp(6), dp(12), dp(6));
        serverBrowserTopBack.setOnClickListener(v -> returnToConnectedView());
        LinearLayout.LayoutParams topBackParams = new LinearLayout.LayoutParams(-2, -2);
        topBackParams.setMargins(0, 0, dp(8), 0);
        topRow.addView(serverBrowserTopBack, topBackParams);

        TextView brand = label("TEAMY BROKER", 12, ACCENT_BLUE, true);
        topRow.addView(brand, new LinearLayout.LayoutParams(0, -2, 1f));

        TextView versionBadge = pill(
            "v" + appVersion + (privateRelease ? " · PRIVATE RELEASE" : " · NO VAULT"),
            NEUTRAL_BG, CARD_BORDER, TEXT_MUTED
        );
        topRow.addView(versionBadge);
        headerCard.addView(topRow);

        serverBrowserTitle = label("Servers & Setup", 24, TEXT_PRIMARY, true);
        serverBrowserTitle.setPadding(0, dp(8), 0, dp(8));
        headerCard.addView(serverBrowserTitle);

        LinearLayout pillRow = horizontalRow();
        pillRow.setGravity(Gravity.CENTER_VERTICAL);
        serverBrowserStatusPill = pill("Checking status…", NEUTRAL_BG, CARD_BORDER, TEXT_MUTED);
        pillRow.addView(serverBrowserStatusPill);
        headerCard.addView(pillRow);

        serverBrowserStatusDetail = label("Checking paired desktop…", 14, TEXT_MUTED, false);
        serverBrowserStatusDetail.setPadding(0, dp(8), 0, dp(2));
        headerCard.addView(serverBrowserStatusDetail);

        serverBrowserNotificationBanner = buildNotificationBanner();
        LinearLayout.LayoutParams sbBannerParams = new LinearLayout.LayoutParams(-1, -2);
        sbBannerParams.setMargins(0, dp(10), 0, 0);
        headerCard.addView(serverBrowserNotificationBanner, sbBannerParams);

        // Preferred Desktop Server Card (shown when paired & not pairing)
        preferredServerCard = card(parent);
        LinearLayout serverTop = horizontalRow();
        serverTop.setGravity(Gravity.CENTER_VERTICAL);
        TextView serverName = label("Preferred Desktop Server", 16, TEXT_PRIMARY, true);
        serverTop.addView(serverName, new LinearLayout.LayoutParams(0, -2, 1f));
        preferredServerBadge = pill("Connected", ACCENT_EMERALD_SOFT, ACCENT_EMERALD, ACCENT_EMERALD_TEXT);
        serverTop.addView(preferredServerBadge);
        preferredServerCard.addView(serverTop);

        preferredServerDetail = label(
            "Auto-connects on launch over mutual-TLS 1.3 via Tailscale. Disconnect before replacing or forgetting this server.",
            13, TEXT_MUTED, false
        );
        preferredServerDetail.setPadding(0, dp(8), 0, dp(10));
        preferredServerCard.addView(preferredServerDetail);

        LinearLayout serverActions = horizontalRow();
        preferredServerPrimaryBtn = styledButton(
            "Open Approvals", ACCENT_BLUE, Color.WHITE, 0, this::onPreferredServerPrimaryAction
        );
        preferredServerPrimaryBtn.setPadding(dp(10), dp(11), dp(10), dp(11));
        preferredServerDisconnectBtn = styledButton(
            "Disconnect", DANGER_BG, DANGER_TEXT, DANGER_BORDER, this::disconnectApprovalConnection
        );
        preferredServerDisconnectBtn.setPadding(dp(10), dp(11), dp(10), dp(11));
        LinearLayout.LayoutParams sLeft = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1.25f);
        sLeft.setMargins(0, 0, dp(6), 0);
        LinearLayout.LayoutParams sRight = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        serverActions.addView(preferredServerPrimaryBtn, sLeft);
        serverActions.addView(preferredServerDisconnectBtn, sRight);
        preferredServerCard.addView(serverActions, new LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ));
        preferredServerCard.setVisibility(View.GONE);

        // Setup, Pairing & Hardware Co-Signer Card
        setupCard = card(parent);

        // --- Step 1: Connect to Desktop ---
        LinearLayout step1Header = horizontalRow();
        step1Header.setGravity(Gravity.CENTER_VERTICAL);
        step1Header.addView(pill("STEP 1", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT));
        TextView step1Title = label("Server Connection String", 17, TEXT_PRIMARY, true);
        step1Title.setPadding(dp(8), 0, dp(8), 0);
        step1Header.addView(step1Title, new LinearLayout.LayoutParams(0, -2, 1f));
        step1Badge = pill("Checking…", NEUTRAL_BG, CARD_BORDER, TEXT_MUTED);
        step1Header.addView(step1Badge);
        setupCard.addView(step1Header);

        TextView step1Hint = label(
            "Copy the one-line setup URI from `teamy-broker phone wizard` or `teamy-broker phone config show --connection-string` on desktop, then tap Paste & Apply.",
            13, TEXT_MUTED, false
        );
        step1Hint.setPadding(0, dp(8), 0, dp(8));
        setupCard.addView(step1Hint);

        connectionStringInput = profileInput("teamy-broker-connect://v1?desktop=...");
        setupCard.addView(connectionStringInput);
        viewport.watch(connectionStringInput);

        Button pasteApply = styledButton(
            "Paste & Apply Connection String", ACCENT_BLUE, Color.WHITE, 0,
            this::pasteAndApplyConnectionString
        );
        setupCard.addView(pasteApply, marginTopParams(8));

        configStatus = label("", 13, TEXT_MUTED, false);
        configStatus.setPadding(0, dp(6), 0, dp(2));
        configStatus.setVisibility(View.GONE);
        setupCard.addView(configStatus);

        manualToggle = styledButton(
            "▸ Manual fields (IPs & Node IDs)", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            () -> {
                manualExpanded = !manualExpanded;
                manualFieldsContainer.setVisibility(manualExpanded ? View.VISIBLE : View.GONE);
                manualToggle.setText(manualExpanded ? "▾ Hide manual fields" : "▸ Manual fields (IPs & Node IDs)");
            }
        );
        setupCard.addView(manualToggle, marginTopParams(8));

        manualFieldsContainer = new LinearLayout(this);
        manualFieldsContainer.setOrientation(LinearLayout.VERTICAL);
        manualFieldsContainer.setVisibility(View.GONE);
        manualFieldsContainer.setPadding(0, dp(8), 0, 0);

        final EditText desktopAddress = profileInput("Desktop Tailscale IPv4 address");
        final EditText phoneAddress = profileInput("Phone Tailscale IPv4 address");
        final EditText desktopNode = profileInput("Desktop Tailscale node ID");
        final EditText phoneNode = profileInput("Phone Tailscale node ID");
        viewport.watch(desktopAddress);
        viewport.watch(phoneAddress);
        viewport.watch(desktopNode);
        viewport.watch(phoneNode);
        manualFieldsContainer.addView(desktopAddress, marginTopParams(4));
        manualFieldsContainer.addView(phoneAddress, marginTopParams(6));
        manualFieldsContainer.addView(desktopNode, marginTopParams(6));
        manualFieldsContainer.addView(phoneNode, marginTopParams(6));

        Button saveManual = styledButton(
            "Save Manual Connection Settings", ACCENT_BLUE_SOFT, ACCENT_BLUE_TEXT, ACCENT_BLUE,
            () -> saveProfile(
                desktopAddress.getText().toString(),
                phoneAddress.getText().toString(),
                desktopNode.getText().toString(),
                phoneNode.getText().toString(),
                () -> {
                    desktopAddress.getText().clear();
                    phoneAddress.getText().clear();
                    desktopNode.getText().clear();
                    phoneNode.getText().clear();
                }
            )
        );
        manualFieldsContainer.addView(saveManual, marginTopParams(8));
        setupCard.addView(manualFieldsContainer);

        addDivider(setupCard);

        // --- Step 2: Pair with Desktop ---
        LinearLayout step2Header = horizontalRow();
        step2Header.setGravity(Gravity.CENTER_VERTICAL);
        step2Header.addView(pill("STEP 2", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT));
        TextView step2Title = label("Pair with Desktop", 17, TEXT_PRIMARY, true);
        step2Title.setPadding(dp(8), 0, 0, 0);
        step2Header.addView(step2Title);
        setupCard.addView(step2Header);

        TextView step2Hint = label(
            "Run `teamy-broker phone wizard` or `teamy-broker phone pair` on desktop, then tap Pair Phone below. Compare all four groups and confirm on BOTH screens.",
            13, TEXT_MUTED, false
        );
        step2Hint.setPadding(0, dp(8), 0, dp(8));
        setupCard.addView(step2Hint);

        pair = styledButton("Pair Phone", ACCENT_BLUE, Color.WHITE, 0, this::pair);
        setupCard.addView(pair, marginTopParams(4));

        replace = styledButton(
            "Replace Phone Identity (Disconnect First)", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            this::pair
        );
        setupCard.addView(replace, marginTopParams(6));

        // Dedicated high-contrast Comparison Code Card
        comparisonCard = new LinearLayout(this);
        comparisonCard.setOrientation(LinearLayout.VERTICAL);
        comparisonCard.setPadding(dp(14), dp(14), dp(14), dp(14));
        comparisonCard.setBackground(roundedBox(ACCENT_INDIGO_BG, ACCENT_BLUE, 2, 14));
        comparisonCard.setVisibility(View.GONE);

        pairingHeadline = label("UKEY2 Pairing Comparison", 13, ACCENT_INDIGO_TEXT, true);
        pairingHeadline.setGravity(Gravity.CENTER_HORIZONTAL);
        comparisonCard.addView(pairingHeadline);

        comparisonCodeView = new TextView(this);
        comparisonCodeView.setTextSize(24);
        comparisonCodeView.setTypeface(Typeface.MONOSPACE, Typeface.BOLD);
        comparisonCodeView.setTextColor(TEXT_PRIMARY);
        comparisonCodeView.setGravity(Gravity.CENTER_HORIZONTAL);
        comparisonCodeView.setPadding(dp(8), dp(12), dp(8), dp(12));
        comparisonCodeView.setSaveEnabled(false);
        comparisonCodeView.setOnClickListener(view -> {
            PairingClient channel = pairing;
            String code = channel == null
                ? null
                : PairingContinuation.copyValue(channel.comparison, foreground, channel.live(), busy);
            if (code == null) return;
            ClipData clip = ClipData.newPlainText("Teamy Broker pairing comparison", code);
            PersistableBundle extras = new PersistableBundle();
            extras.putBoolean("android.content.extra.IS_SENSITIVE", true);
            clip.getDescription().setExtras(extras);
            getSystemService(ClipboardManager.class).setPrimaryClip(clip);
            Toast.makeText(this, "Comparison code copied", Toast.LENGTH_SHORT).show();
        });
        comparisonCard.addView(comparisonCodeView);

        comparisonButtonRow = horizontalRow();
        match = styledButton("Codes Match", ACCENT_EMERALD, Color.WHITE, 0, this::match);
        reject = styledButton("Reject", DANGER_BG, DANGER_TEXT, DANGER_BORDER, () -> {
            closeReason(PairingDiagnostics.Close.EXPLICIT_REJECT);
            endPair();
        });
        LinearLayout.LayoutParams mLeft = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        mLeft.setMargins(0, dp(4), dp(4), 0);
        LinearLayout.LayoutParams mRight = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        mRight.setMargins(dp(4), dp(4), 0, 0);
        comparisonButtonRow.addView(match, mLeft);
        comparisonButtonRow.addView(reject, mRight);
        comparisonCard.addView(comparisonButtonRow, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));

        setupCard.addView(comparisonCard, marginTopParams(10));

        addDivider(setupCard);

        // --- Step 3: Hardware Co-Signer & Advanced ---
        LinearLayout step3Header = horizontalRow();
        step3Header.setGravity(Gravity.CENTER_VERTICAL);
        step3Header.addView(pill("STEP 3", ACCENT_EMERALD_SOFT, ACCENT_EMERALD, ACCENT_EMERALD_TEXT));
        TextView step3Title = label("Hardware Co-Signer & Advanced", 17, TEXT_PRIMARY, true);
        step3Title.setPadding(dp(8), 0, 0, 0);
        step3Header.addView(step3Title);
        setupCard.addView(step3Header);

        TextView cosignerLabel = label("Android Keystore ECDSA P-256 SHA-256 Fingerprint", 13, TEXT_MUTED, true);
        cosignerLabel.setPadding(0, dp(8), 0, dp(4));
        setupCard.addView(cosignerLabel);

        cosignerInfo = new TextView(this);
        cosignerInfo.setText("Loading hardware co-signer key…");
        cosignerInfo.setTextSize(13);
        cosignerInfo.setTypeface(Typeface.MONOSPACE);
        cosignerInfo.setTextColor(TEXT_PRIMARY);
        cosignerInfo.setPadding(dp(12), dp(10), dp(12), dp(10));
        cosignerInfo.setBackground(roundedBox(BG_CANVAS, CARD_BORDER, 1, 10));
        cosignerInfo.setSaveEnabled(false);
        setupCard.addView(cosignerInfo);

        copyCosignerSpki = styledButton("Copy Co-Signer SPKI", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER, () -> {
            String spki = cachedCosignerSpki;
            if (spki == null || spki.isEmpty()) {
                Toast.makeText(this, "Co-signer SPKI unavailable", Toast.LENGTH_SHORT).show();
                return;
            }
            ClipData clip = ClipData.newPlainText("Teamy Broker phone co-signer SPKI", spki);
            getSystemService(ClipboardManager.class).setPrimaryClip(clip);
            Toast.makeText(this, "Co-signer SPKI copied", Toast.LENGTH_SHORT).show();
        });
        copyCosignerSpki.setEnabled(false);
        setupCard.addView(copyCosignerSpki, marginTopParams(8));

        LinearLayout utilRow = horizontalRow();
        Button enableNotificationsBtn = styledButton(
            "Enable Notifications", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            () -> notifications.enable()
        );
        enableNotificationsBtn.setPadding(dp(10), dp(12), dp(10), dp(12));
        Button copyDebugBtn = styledButton(
            "Copy Debug Info", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            this::copySafeDebugInfo
        );
        copyDebugBtn.setPadding(dp(10), dp(12), dp(10), dp(12));
        LinearLayout.LayoutParams uLeft = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        uLeft.setMargins(0, dp(8), dp(4), 0);
        LinearLayout.LayoutParams uRight = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        uRight.setMargins(dp(4), dp(8), 0, 0);
        utilRow.addView(enableNotificationsBtn, uLeft);
        utilRow.addView(copyDebugBtn, uRight);
        setupCard.addView(utilRow, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));

        addDivider(setupCard);

        TextView dangerHint = label(
            "Replacing a paired desktop requires forgetting this phone identity and running `teamy-broker phone revoke` on desktop.",
            12, TEXT_MUTED, false
        );
        dangerHint.setPadding(0, 0, 0, dp(8));
        setupCard.addView(dangerHint);

        Button forgetBtn = styledButton("Forget Phone Identity", DANGER_BG, DANGER_TEXT, DANGER_BORDER, () -> {
            endPair();
            connectingStartedAtMs = 0L;
            stopService(new Intent(this, PhoneService.class));
            actor.execute(() -> {
                try {
                    PhoneIdentity.forget(this);
                    cachedCosignerSpki = null;
                    runOnUiThread(() -> {
                        screenState.onIdentityForgotten();
                        setPairingFeedback("Phone identity forgotten. Also run `teamy-broker phone revoke` on desktop.", false);
                        cosignerInfo.setText("Hardware co-signer key deleted.");
                        copyCosignerSpki.setEnabled(false);
                        render();
                    });
                } catch (Exception e) {
                    runOnUiThread(() -> setPairingFeedback("Identity deletion failed.", true));
                }
            });
        });
        setupCard.addView(forgetBtn);
    }

    private void onPreferredServerPrimaryAction() {
        if (PhoneService.snapshot().service != null) {
            returnToConnectedView();
        } else {
            screenState.onManualConnectRequested(PhoneIdentity.paired(this), pairing != null);
            startApprovalConnection(false);
            render();
        }
    }

    private void pasteAndApplyConnectionString() {
        String candidate = connectionStringInput.getText().toString().trim();
        if (candidate.isEmpty()) {
            ClipboardManager clipboard = getSystemService(ClipboardManager.class);
            if (clipboard != null && clipboard.hasPrimaryClip()) {
                ClipData clip = clipboard.getPrimaryClip();
                if (clip != null && clip.getItemCount() > 0) {
                    CharSequence text = clip.getItemAt(0).coerceToText(this);
                    if (text != null) {
                        candidate = text.toString().trim();
                    }
                }
            }
        }
        if (candidate.isEmpty()) {
            showConfigFeedback("Clipboard and input box are empty. Copy the `teamy-broker-connect://v1?...` URI from desktop first.", true);
            return;
        }
        if (busy || pairing != null || PhoneService.snapshot().service != null) {
            showConfigFeedback("Disconnect active pairing and the approval connection before changing settings.", true);
            return;
        }
        try {
            PrivatePhoneConfig profile = PhoneConnectionString.parse(candidate);
            PhoneConfigStore.save(this, profile);
            connectionStringInput.getText().clear();
            configPresent = true;
            showConfigFeedback("Connection settings applied ✓ — proceed to Step 2 to pair.", false);
            Toast.makeText(this, "Connection settings saved", Toast.LENGTH_SHORT).show();
            render();
        } catch (Exception rejected) {
            showConfigFeedback("Connection string rejected or phone is paired. Forget identity first to replace a paired peer.", true);
        }
    }

    private void saveProfile(String desktop, String phone, String desktopNode, String phoneNode, Runnable clearInputs) {
        if (busy || pairing != null || PhoneService.snapshot().service != null) {
            showConfigFeedback("Disconnect active pairing and the approval connection before changing settings.", true);
            return;
        }
        try {
            PrivatePhoneConfig profile = new PrivatePhoneConfig(desktop, phone, desktopNode, phoneNode);
            PhoneConfigStore.save(this, profile);
            clearInputs.run();
            configPresent = true;
            showConfigFeedback("Private connection settings saved ✓", false);
            render();
        } catch (Exception unavailable) {
            showConfigFeedback("Connection settings rejected or unavailable. Forget a paired peer before changing settings.", true);
        }
    }

    private void handleDeepLink(Intent intent, boolean fromNewIntent) {
        if (intent == null) return;
        String rawUri = intent.getDataString();
        if (!ConnectionDeepLink.isDeepLink(rawUri)) {
            if (fromNewIntent) {
                screenState.onOrdinaryIntent(PhoneIdentity.paired(this), pairing != null);
            }
            return;
        }
        intent.setData(null);
        boolean paired = PhoneIdentity.paired(this);
        boolean sessionBusy = busy || pairing != null || PhoneService.snapshot().service != null;
        ConnectionDeepLink.Decision decision = ConnectionDeepLink.evaluate(rawUri, paired, sessionBusy);
        switch (decision.action) {
            case APPLY:
                try {
                    PhoneConfigStore.save(this, decision.config);
                    connectionStringInput.getText().clear();
                    configPresent = true;
                    screenState.onConnectDeepLinkHandled();
                    showConfigFeedback(decision.message, false);
                    Toast.makeText(this, "Connection string applied from link", Toast.LENGTH_SHORT).show();
                } catch (Exception rejected) {
                    screenState.onConnectDeepLinkHandled();
                    showConfigWarning(ConnectionDeepLink.FEEDBACK_ALREADY_PAIRED);
                }
                break;
            case ALREADY_PAIRED:
                screenState.onConnectDeepLinkHandled();
                showConfigWarning(decision.message);
                break;
            case BUSY:
            case REJECTED:
                screenState.onConnectDeepLinkHandled();
                showConfigFeedback(decision.message, true);
                break;
            case IGNORE:
            default:
                break;
        }
    }

    private void showConfigFeedback(String message, boolean error) {
        configStatus.setText(message);
        configStatus.setTextColor(error ? DANGER_TEXT : ACCENT_EMERALD_TEXT);
        configStatus.setVisibility(View.VISIBLE);
    }

    private void showConfigWarning(String message) {
        configStatus.setText(message);
        configStatus.setTextColor(ACCENT_AMBER_TEXT);
        configStatus.setVisibility(View.VISIBLE);
    }

    private void setPairingFeedback(String message, boolean error) {
        lastPairingFeedback = message;
        lastPairingFeedbackIsError = error;
    }

    private void disconnectApprovalConnection() {
        screenState.onManualDisconnect();
        connectingStartedAtMs = 0L;
        stopService(new Intent(this, PhoneService.class));
        render();
    }

    private void toggleApprovalConnection() {
        if (PhoneService.snapshot().service != null) {
            disconnectApprovalConnection();
            return;
        }
        screenState.onManualConnectRequested(PhoneIdentity.paired(this), pairing != null);
        startApprovalConnection(false);
        render();
    }

    private void startApprovalConnection(boolean automatic) {
        if (PhoneService.snapshot().service != null) {
            return;
        }
        try {
            PhoneConfigStore.load(this);
            configPresent = true;
        } catch (Exception unavailable) {
            configPresent = false;
            if (!automatic) {
                screenState.openServerBrowser();
                showConfigFeedback("Configure connection settings in Step 1 first.", true);
                render();
            }
            return;
        }
        NotificationManager manager = getSystemService(NotificationManager.class);
        if (manager == null
            || !manager.areNotificationsEnabled()
            || (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED)) {
            if (!automatic) {
                notifications.enable();
                Toast.makeText(this, "Enable notifications, then tap Connect again.", Toast.LENGTH_SHORT).show();
            }
            return;
        }
        NotificationChannel channel = manager.getNotificationChannel("approval-connection");
        if (channel != null && channel.getImportance() == NotificationManager.IMPORTANCE_NONE) {
            if (!automatic) {
                Toast.makeText(this, "Approval connection channel is blocked in Android notification settings.", Toast.LENGTH_SHORT).show();
            }
            return;
        }
        try {
            connectingStartedAtMs = SystemClock.elapsedRealtime();
            startForegroundService(new Intent(this, PhoneService.class).setAction("start"));
        } catch (Exception e) {
            connectingStartedAtMs = 0L;
            if (!automatic) {
                Toast.makeText(this, "Open this screen and enable notifications before starting.", Toast.LENGTH_SHORT).show();
            }
        }
    }

    private boolean notificationsReady() {
        NotificationManager manager = getSystemService(NotificationManager.class);
        if (manager == null || !manager.areNotificationsEnabled()) return false;
        if (Build.VERSION.SDK_INT >= 33
            && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            return false;
        }
        NotificationChannel channel = manager.getNotificationChannel("approval-connection");
        return channel == null || channel.getImportance() != NotificationManager.IMPORTANCE_NONE;
    }

    private void loadInitialConfigState() {
        actor.execute(() -> {
            boolean present;
            try {
                PhoneConfigStore.load(this);
                present = true;
            } catch (Exception unavailable) {
                present = false;
            }
            configPresent = present;
            runOnUiThread(this::render);
        });
    }

    private void loadCosignerIdentity() {
        actor.execute(() -> {
            try {
                String spki = PhoneCosigner.spkiBase64();
                String fingerprint = CosignerKeyPolicy.formatFingerprint(PhoneCosigner.spkiFingerprintHex());
                cachedCosignerSpki = spki;
                runOnUiThread(() -> {
                    cosignerInfo.setText(fingerprint);
                    copyCosignerSpki.setEnabled(true);
                });
            } catch (Exception unavailable) {
                cachedCosignerSpki = null;
                runOnUiThread(() -> {
                    cosignerInfo.setText("Unavailable on this device");
                    copyCosignerSpki.setEnabled(false);
                });
            }
        });
    }

    private void styleApprovalCard(boolean cosign, boolean tier1Signing, boolean tier2Signing) {
        if (cosign || tier1Signing) {
            approvalCard.setBackground(roundedBox(COSIGN_CARD_BG, ACCENT_AMBER_BORDER, 2, 16));
        } else if (tier2Signing) {
            approvalCard.setBackground(roundedBox(Color.WHITE, ACCENT_BLUE, 2, 16));
        } else {
            approvalCard.setBackground(roundedBox(Color.WHITE, CARD_BORDER, 1, 16));
        }
    }

    private void render() {
        if (pairing != null && !pairing.live()) {
            closeReason(pairing.closeReason() == PairingDiagnostics.Close.NONE
                ? PairingDiagnostics.Close.DEADLINE
                : pairing.closeReason());
            endPair();
            return;
        }

        boolean paired = PhoneIdentity.paired(this);
        boolean pairingActive = pairing != null;
        PhoneService.State serviceState = PhoneService.snapshot();
        boolean serviceRunning = serviceState.service != null;
        if (serviceRunning) {
            connectingStartedAtMs = 0L;
        }
        boolean notificationsOk = notificationsReady();

        if (screenState.consumeAutoConnect(
            foreground,
            paired,
            configPresent,
            notificationsOk,
            serviceRunning,
            serviceState.status,
            pairingActive,
            busy
        )) {
            startApprovalConnection(true);
        }

        boolean startingService = !serviceRunning
            && connectingStartedAtMs > 0L
            && (SystemClock.elapsedRealtime() - connectingStartedAtMs) < SERVICE_STARTUP_GRACE_MS;
        boolean connected = serviceRunning && serviceState.status != null && serviceState.status.startsWith("Connected");
        boolean retrying = serviceRunning && serviceState.status != null && serviceState.status.startsWith("Disconnected");
        PhoneService.Pending pending = serviceState.pending;
        boolean available = pending != null && pending.live() && serviceRunning;

        if (ConnectionDeepLink.shouldClearPairingFeedback(
            paired,
            connected,
            serviceRunning,
            lastPairingFeedbackIsError,
            lastPairingFeedback
        )) {
            lastPairingFeedback = "";
        }

        BrokerScreenState.Screen activeScreen = screenState.screen(paired, pairingActive);
        boolean canReturn = screenState.canReturnToConnected(paired, pairingActive);
        if (activeScreen != lastRenderedScreen) {
            lastRenderedScreen = activeScreen;
            if (scroll != null) {
                scroll.scrollTo(0, 0);
            }
        }

        connectedView.setVisibility(activeScreen == BrokerScreenState.Screen.CONNECTED_APPROVALS ? View.VISIBLE : View.GONE);
        serverBrowserView.setVisibility(activeScreen == BrokerScreenState.Screen.SERVER_BROWSER ? View.VISIBLE : View.GONE);
        connectedDockRow.setVisibility(activeScreen == BrokerScreenState.Screen.CONNECTED_APPROVALS ? View.VISIBLE : View.GONE);
        serverBrowserDockRow.setVisibility(activeScreen == BrokerScreenState.Screen.SERVER_BROWSER ? View.VISIBLE : View.GONE);
        backToApprovalsButton.setVisibility(canReturn ? View.VISIBLE : View.GONE);

        // Connected view header status
        if (connected) {
            stylePill(statusPill, "Connected · Listening", ACCENT_EMERALD_SOFT, ACCENT_EMERALD, ACCENT_EMERALD_TEXT);
            statusDetail.setText(serviceState.status);
        } else if (retrying) {
            stylePill(statusPill, "Reconnecting…", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
            statusDetail.setText(serviceState.status);
        } else if (serviceRunning || startingService) {
            stylePill(statusPill, "Connecting…", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT);
            statusDetail.setText("Connecting to paired desktop over Tailscale…");
        } else {
            stylePill(statusPill, "Disconnected", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
            statusDetail.setText(notificationsOk
                ? "Connection paused. Tap Connect below or open Servers."
                : "Enable notifications below to start the approval connection.");
        }
        notificationBanner.setVisibility(notificationsOk ? View.GONE : View.VISIBLE);

        // Connected bottom dock toggle
        if (serviceRunning || startingService) {
            connectionToggle.setText("Disconnect");
            connectionToggle.setBackground(roundedBox(DANGER_BG, DANGER_BORDER, 1, 12));
            connectionToggle.setTextColor(DANGER_TEXT);
            connectionToggle.setEnabled(serviceRunning);
        } else {
            connectionToggle.setText("Connect");
            connectionToggle.setBackground(roundedBox(ACCENT_BLUE, 0, 0, 12));
            connectionToggle.setTextColor(Color.WHITE);
            connectionToggle.setEnabled(!busy && !pairingActive && paired);
        }

        // Server Browser header, pending banner & preferred server summary
        boolean showPendingBanner = screenState.showPendingBannerInServerBrowser(paired, pairingActive, available);
        pendingApprovalBanner.setVisibility(showPendingBanner ? View.VISIBLE : View.GONE);
        if (showPendingBanner) {
            long bannerRemainingMs = Math.max(0L, pending.deadline - SystemClock.elapsedRealtime());
            pendingApprovalBannerText.setText(
                "Pending desktop approval · " + ApprovalTimeline.formatRemainingSeconds(bannerRemainingMs)
            );
        }

        serverBrowserTopBack.setVisibility(canReturn ? View.VISIBLE : View.GONE);
        serverBrowserTitle.setText(paired ? "Servers & Setup" : "Pair a Desktop Server");
        serverBrowserNotificationBanner.setVisibility(notificationsOk ? View.GONE : View.VISIBLE);

        if (pairingActive) {
            stylePill(serverBrowserStatusPill, "Pairing active", ACCENT_INDIGO_BG, ACCENT_BLUE, ACCENT_INDIGO_TEXT);
            serverBrowserStatusDetail.setText("Verify the 4-group comparison code in Step 2 below.");
        } else if (!paired) {
            if (configPresent) {
                stylePill(serverBrowserStatusPill, "2. Ready to pair", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT);
                serverBrowserStatusDetail.setText("Run `teamy-broker phone wizard` on desktop, then tap Pair Phone in Step 2.");
            } else {
                stylePill(serverBrowserStatusPill, "1. Setup needed", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
                serverBrowserStatusDetail.setText("Paste your desktop connection string in Step 1 below.");
            }
        } else if (connected) {
            stylePill(serverBrowserStatusPill, "Paired Server · Connected", ACCENT_EMERALD_SOFT, ACCENT_EMERALD, ACCENT_EMERALD_TEXT);
            serverBrowserStatusDetail.setText("Connected to your preferred desktop. Return to Approvals or disconnect to change servers.");
        } else if (serviceRunning || startingService) {
            stylePill(serverBrowserStatusPill, "Paired Server · Connecting", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT);
            serverBrowserStatusDetail.setText(serviceRunning ? serviceState.status : "Connecting to paired desktop…");
        } else {
            stylePill(serverBrowserStatusPill, "Paired Server · Disconnected", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
            serverBrowserStatusDetail.setText("Desktop is paired. Tap Connect to resume approvals or replace/forget identity below.");
        }

        boolean showPreferredServer = paired && !pairingActive;
        preferredServerCard.setVisibility(showPreferredServer ? View.VISIBLE : View.GONE);
        if (showPreferredServer) {
            if (connected) {
                stylePill(preferredServerBadge, "Connected", ACCENT_EMERALD_SOFT, ACCENT_EMERALD, ACCENT_EMERALD_TEXT);
                preferredServerDetail.setText("Auto-connects on launch over mutual-TLS 1.3 via Tailscale. Disconnect first if you want to replace or forget this server.");
                preferredServerPrimaryBtn.setText("Open Approvals");
                preferredServerDisconnectBtn.setVisibility(View.VISIBLE);
            } else if (serviceRunning || startingService) {
                stylePill(preferredServerBadge, retrying ? "Reconnecting" : "Connecting", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
                preferredServerDetail.setText(serviceRunning ? serviceState.status : "Establishing mutual-TLS 1.3 connection over Tailscale…");
                preferredServerPrimaryBtn.setText("Open Approvals");
                preferredServerDisconnectBtn.setVisibility(serviceRunning ? View.VISIBLE : View.GONE);
            } else {
                stylePill(preferredServerBadge, "Disconnected", NEUTRAL_BG, CARD_BORDER, TEXT_MUTED);
                preferredServerDetail.setText("Connection paused. Tap Connect to Server to resume desktop approvals, or replace settings below.");
                preferredServerPrimaryBtn.setText("Connect to Server");
                preferredServerDisconnectBtn.setVisibility(View.GONE);
            }
        }

        // Step 1 status badge
        if (configPresent) {
            stylePill(step1Badge, "Configured ✓", ACCENT_EMERALD_SOFT, ACCENT_EMERALD, ACCENT_EMERALD_TEXT);
        } else {
            stylePill(step1Badge, "Required", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
        }

        // Active Request Card (focused view when paired)
        selected = available ? pending.id : null;
        if (!Objects.equals(inputRequest, selected)) {
            clearInput();
            clearPfxInput();
            inputRequest = selected;
            selectedDuration = ApprovalDuration.ONCE_15M;
            renderedDurationCap = -1L;
            renderedDurationTier = "";
            pfxExpandedByUser = false;
            accountRevealed = false;
        }
        boolean cosign = available && pending.cosign && pending.updateManifest != null;
        boolean signing = available && pending.signing && pending.signingPayload != null && !cosign;
        boolean credential = available && pending.credential && !cosign && !signing;
        boolean supply = (credential && pending.supply) || signing;
        boolean waiting = available && pending.submitted.get();
        boolean showDurations = !waiting && (
            (credential && !pending.syntheticFixture && "idle".equals(pending.providerState))
            || signing
        );
        String activeTier = signing ? pending.signingPayload.tier : ApprovalDuration.TIER_STANDARD;
        long activeCap = signing ? pending.signingPayload.maxGrantDurationSeconds : (credential ? pending.maxGrantDurationSeconds : 0L);
        renderDurationPills(showDurations, activeTier, showDurations ? activeCap : 0L);
        boolean highAttentionSigning = signing && (pending.signingPayload.isTier1() || pending.signingPayload.isLocalTls());
        styleApprovalCard(cosign, highAttentionSigning, signing && !highAttentionSigning);

        long remainingMs = available ? Math.max(0L, pending.deadline - SystemClock.elapsedRealtime()) : 0L;
        if (!available) {
            if (connected) {
                stylePill(requestBadge, "READY", ACCENT_EMERALD_SOFT, ACCENT_EMERALD, ACCENT_EMERALD_TEXT);
                requestIdleTitle.setText("Connected & ready for desktop approvals");
                requestIdle.setText("New desktop credential, signing, and update co-sign requests appear here automatically.");
            } else if (retrying) {
                stylePill(requestBadge, "RECONNECTING", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
                requestIdleTitle.setText("Reconnecting to paired desktop…");
                requestIdle.setText("Waiting for Tailscale mutual-TLS 1.3 reconnection. Active requests will appear here automatically.");
            } else if (serviceRunning || startingService) {
                stylePill(requestBadge, "CONNECTING", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT);
                requestIdleTitle.setText("Connecting to paired desktop…");
                requestIdle.setText("Establishing your encrypted approval channel over Tailscale.");
            } else {
                stylePill(requestBadge, "DISCONNECTED", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
                requestIdleTitle.setText("Approval connection paused");
                requestIdle.setText("Tap Connect below to resume listening for desktop requests, or open Servers to switch or manage your paired desktop.");
            }
            requestCountdown.setVisibility(View.GONE);
            requestTimingRow.setVisibility(View.GONE);
            requestIdleTitle.setVisibility(View.VISIBLE);
            requestIdle.setVisibility(View.VISIBLE);
            requestRowsContainer.setVisibility(View.GONE);
            approvalFootnote.setVisibility(View.GONE);
            renderedRequestKey = "";
        } else {
            requestIdleTitle.setVisibility(View.GONE);
            requestIdle.setVisibility(View.GONE);
            requestRowsContainer.setVisibility(View.VISIBLE);
            requestTimingRow.setVisibility(View.VISIBLE);
            approvalFootnote.setVisibility(supply ? View.VISIBLE : View.GONE);
            if (cosign) {
                stylePill(requestBadge, "SERVICE UPDATE CO-SIGN (HARDWARE KEY)", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
            } else if (signing) {
                if (pending.signingPayload.isTier1() || pending.signingPayload.isLocalTls()) {
                    stylePill(requestBadge, pending.signingPayload.badgeText(), ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
                } else {
                    stylePill(requestBadge, pending.signingPayload.badgeText(), ACCENT_INDIGO_BG, ACCENT_BLUE, ACCENT_INDIGO_TEXT);
                }
            } else if (credential) {
                stylePill(requestBadge, pending.syntheticFixture ? "ISOLATED FIXTURE" : "CREDENTIAL REQUEST", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT);
            } else {
                stylePill(requestBadge, "PREVIEW", ACCENT_EMERALD_SOFT, ACCENT_EMERALD, ACCENT_EMERALD_TEXT);
            }
            requestCountdown.setVisibility(View.VISIBLE);
            requestCountdown.setText(waiting
                ? (cosign ? "Signing…" : (signing ? "Submitting…" : "Sending…"))
                : ApprovalTimeline.formatRemainingSeconds(remainingMs));

            ApprovalTimeline timeline = pending.timeline;
            requestStarted.setText(timeline.formatStartedAndElapsed(System.currentTimeMillis()));
            String extLabel = timeline.formatExtensionLabel();
            if (extLabel != null) {
                boolean warm = cosign || highAttentionSigning;
                stylePill(
                    requestExtensionBadge,
                    extLabel,
                    warm ? ACCENT_AMBER_BG : ACCENT_BLUE_SOFT,
                    warm ? ACCENT_AMBER_BORDER : ACCENT_BLUE,
                    warm ? ACCENT_AMBER_TEXT : ACCENT_BLUE_TEXT
                );
                requestExtensionBadge.setVisibility(View.VISIBLE);
            } else {
                requestExtensionBadge.setVisibility(View.GONE);
            }

            String key = pending.id + "|" + pending.providerState + "|" + cosign + "|" + signing + "|" + credential + "|" + supply + "|" + pending.syntheticFixture + "|" + accountRevealed;
            if (!key.equals(renderedRequestKey)) {
                rebuildRequestRows(pending, cosign, signing, credential, supply);
                renderedRequestKey = key;
            }
        }

        boolean showPfxToggle = signing && !waiting && pending.signingPayload.pfxCached;
        boolean showPfxBox = signing && !waiting && (!pending.signingPayload.pfxCached || pfxExpandedByUser);
        pfxToggle.setVisibility(showPfxToggle ? View.VISIBLE : View.GONE);
        if (showPfxToggle) {
            pfxToggle.setText(pfxExpandedByUser
                ? "▾ Hide optional PFX Base64 override"
                : "▸ Supply / replace cached PFX Base64 (optional)");
        }
        pfxContainer.setVisibility(showPfxBox ? View.VISIBLE : View.GONE);
        if (showPfxBox && pfxInput != null) {
            int stagedLen = pfxInput.getText().length();
            pfxStatusNote.setText(stagedLen > 0
                ? "Encrypted PFX Base64 staged (" + stagedLen + " chars) — now enter passphrase below."
                : "Paste encrypted PFX / PKCS#12 Base64 from mobile 1Password (will be cached encrypted on desktop).");
        }

        input.setHint(signing
            ? "Signing passphrase from mobile 1Password"
            : "Credential value · stays on this request");
        input.setImportantForAutofill(credential && pending.syntheticFixture
            ? View.IMPORTANT_FOR_AUTOFILL_NO
            : View.IMPORTANT_FOR_AUTOFILL_YES);
        input.setVisibility(supply && !waiting ? View.VISIBLE : View.GONE);
        boolean showSupplyHelpers = supply && !waiting && !(credential && pending.syntheticFixture);
        supplyHelperRow.setVisibility(showSupplyHelpers ? View.VISIBLE : View.GONE);
        if (showSupplyHelpers) {
            openOnePassword.setText(OnePasswordHelper.openButtonLabel(activeItemSearchHint(pending)));
        }
        send.setVisibility(supply ? View.VISIBLE : View.GONE);
        send.setEnabled(supply && !waiting);
        send.setText(signing
            ? (pending.signingPayload.isLocalTls()
                ? (pending.signingPayload.pfxCached && !pfxExpandedByUser
                    ? "Issue with Passphrase (Phone)"
                    : "Issue with PFX & Passphrase (Phone)")
                : (pending.signingPayload.pfxCached && !pfxExpandedByUser
                    ? "Sign with Passphrase (Phone)"
                    : "Sign with PFX & Passphrase (Phone)"))
            : "Send Secret from Phone");

        approve.setVisibility(available ? View.VISIBLE : View.GONE);
        actionRow.setVisibility(available ? View.VISIBLE : View.GONE);
        if (cosign) {
            approve.setText("Co-Sign with Hardware Key");
            approve.setBackground(roundedBox(ACCENT_EMERALD, 0, 0, 12));
        } else if (signing) {
            approve.setText("Use Desktop 1Password");
            approve.setBackground(roundedBox(ACCENT_BLUE, 0, 0, 12));
        } else {
            approve.setText(credential
                ? (pending.syntheticFixture ? "Use Fixture Provider" : "Use Desktop 1Password")
                : "Approve Harmless Preview");
            approve.setBackground(roundedBox(ACCENT_BLUE, 0, 0, 12));
        }
        approve.setEnabled(available && !waiting && (cosign || signing || !credential || "idle".equals(pending.providerState)));
        boolean showExtend = available && !cosign;
        extendTimeout.setVisibility(showExtend ? View.VISIBLE : View.GONE);
        if (showExtend) {
            boolean extendingNow = pending.extending.get();
            boolean canExtend = !waiting && !extendingNow && pending.timeline.canExtend();
            extendTimeout.setEnabled(canExtend);
            extendTimeout.setText(extendingNow ? "+30s…" : (pending.timeline.canExtend() ? "+30s" : "Max"));
            if (canExtend) {
                extendTimeout.setBackground(roundedBox(ACCENT_BLUE_SOFT, ACCENT_BLUE, 1, 12));
                extendTimeout.setTextColor(ACCENT_BLUE_TEXT);
            } else {
                extendTimeout.setBackground(roundedBox(NEUTRAL_BG, CARD_BORDER, 1, 12));
                extendTimeout.setTextColor(TEXT_MUTED);
            }
        }
        deny.setEnabled(available && !waiting);
        cancel.setEnabled(available && !waiting);
        if (waiting || !available) {
            clearInput();
            clearPfxInput();
        }
        syncScreenCaptureProtection();
        updateSettingsButtonLabels();

        // Step 2 pairing buttons & Comparison Card (inside Server Browser)
        pair.setVisibility(paired ? View.GONE : View.VISIBLE);
        replace.setVisibility(paired ? View.VISIBLE : View.GONE);
        pair.setEnabled(!busy && !pairingActive && !paired && !serviceRunning);
        replace.setEnabled(!busy && !pairingActive && paired && !serviceRunning);
        match.setEnabled(!busy && pairingActive && pairing.comparison != null);
        reject.setEnabled(pairingActive);

        renderComparisonCard();
    }

    private void updateSettingsButtonLabels() {
        String text = flagSecureApplied ? "Settings · Locked" : "Settings";
        if (settingsButton != null) settingsButton.setText(text);
        if (serverSettingsButton != null) serverSettingsButton.setText(text);
    }

    private void renderComparisonCard() {
        PairingClient active = pairing;
        if (active != null) {
            comparisonCard.setVisibility(View.VISIBLE);
            comparisonButtonRow.setVisibility(View.VISIBLE);
            if (active.comparison != null && !busy) {
                comparisonCard.setBackground(roundedBox(ACCENT_INDIGO_BG, ACCENT_BLUE, 2, 14));
                pairingHeadline.setText("VERIFY ALL FOUR GROUPS ON BOTH SCREENS");
                pairingHeadline.setTextColor(ACCENT_INDIGO_TEXT);
                comparisonCodeView.setText(active.comparison);
                comparisonCodeView.setTextSize(26);
                comparisonCodeView.setTypeface(Typeface.MONOSPACE, Typeface.BOLD);
            } else {
                comparisonCard.setBackground(roundedBox(NEUTRAL_BG, CARD_BORDER, 1, 14));
                pairingHeadline.setText(pairingStage == PairingDiagnostics.Stage.CONFIRMING || pairingStage == PairingDiagnostics.Stage.ENROLLING
                    ? "COMPLETING ENROLLMENT…"
                    : "CONNECTING TO DESKTOP…");
                pairingHeadline.setTextColor(TEXT_MUTED);
                comparisonCodeView.setText("Waiting for UKEY2 handshake over Tailscale…");
                comparisonCodeView.setTextSize(15);
                comparisonCodeView.setTypeface(Typeface.DEFAULT, Typeface.NORMAL);
            }
        } else if (!lastPairingFeedback.isEmpty()) {
            comparisonCard.setVisibility(View.VISIBLE);
            comparisonButtonRow.setVisibility(View.GONE);
            comparisonCard.setBackground(roundedBox(
                lastPairingFeedbackIsError ? DANGER_BG : ACCENT_EMERALD_SOFT,
                lastPairingFeedbackIsError ? DANGER_BORDER : ACCENT_EMERALD,
                1, 14
            ));
            pairingHeadline.setText(lastPairingFeedbackIsError ? "PAIRING STATUS" : "ENROLLMENT UPDATE");
            pairingHeadline.setTextColor(lastPairingFeedbackIsError ? DANGER_TEXT : ACCENT_EMERALD_TEXT);
            comparisonCodeView.setText(lastPairingFeedback);
            comparisonCodeView.setTextSize(14);
            comparisonCodeView.setTypeface(Typeface.DEFAULT, Typeface.NORMAL);
        } else {
            comparisonCard.setVisibility(View.GONE);
        }
    }

    private void rebuildRequestRows(PhoneService.Pending pending, boolean cosign, boolean signing, boolean credential, boolean supply) {
        requestRowsContainer.removeAllViews();
        if (cosign) {
            UpdateManifestPayload m = pending.updateManifest;
            addDetailRow("Target service", m.targetService, false);
            addDetailRow("App version", m.appVersion, false);
            addDetailRow("Git revision", m.gitRevision, true);
            addDetailRow("Update sequence", String.valueOf(m.updateSequence), false);
            addDetailRow("Build Unix ms", String.valueOf(m.buildUnixMs), true);
            addDetailRow("EXE SHA-256", m.exeSha256, true);
        } else if (signing) {
            SigningPayload s = pending.signingPayload;
            if (s.isLocalTls()) {
                addDetailRow("Target", s.targetApp, false);
                addDetailRow("Type", "Local TLS Certificate (Root CA)", false);
                addDetailRow("Common Name", s.tlsCommonName, true);
                addDetailRow("SANs", s.tlsSans, true);
                addDetailRow("Validity", s.tlsValidityDays + " days", false);
                addDetailRow("Cert output", s.artifactPath, true);
                addDetailRow("Key output", s.tlsKeyOutPath, true);
                addDetailRow(
                    "Expected Root CA SHA-256",
                    s.tlsExpectedCaSha256 != null ? s.tlsExpectedCaSha256 : "Not pinned",
                    s.tlsExpectedCaSha256 != null
                );
                addItemHintRow(
                    "Root CA Key",
                    OnePasswordHelper.formatReferenceSummary(s.displayLabel, s.passphraseSecretRef),
                    OnePasswordHelper.itemSearchHint(s.displayLabel, s.pfxSecretRef)
                );
            } else {
                addDetailRow("Target", s.targetApp + " · " + s.artifactName, false);
                addDetailRow("Format", s.isApk ? "Android APK (apksigner)" : "Windows Authenticode (signtool)", false);
                addDetailRow("Artifact SHA-256", s.expectedSha256, true);
                if (s.isApk && s.apkSigningAlias != null) {
                    addDetailRow("APK Key Alias", s.apkSigningAlias, true);
                }
                if (s.isApk && s.apkExpectedSignerSha256 != null) {
                    addDetailRow("Expected Signer SHA-256", s.apkExpectedSignerSha256, true);
                }
                addItemHintRow("Signing Key", OnePasswordHelper.formatReferenceSummary(s.displayLabel, s.passphraseSecretRef), OnePasswordHelper.itemSearchHint(s.displayLabel, s.pfxSecretRef));
            }
            addDetailRow("Caller", s.requestingApp + " (PID " + s.connectedProcessId + ")", false);
            if (s.callerChain != null && !s.callerChain.isEmpty()) {
                addDetailRow("Caller chain", s.callerChain, false);
            }
            addDetailRow("Purpose", s.purpose, false);
            addAccountRow(s.account);
            String cacheBanner = s.isLocalTls()
                ? (s.pfxCached
                    ? "Encrypted Root CA PFX cached on desktop — paste passphrase from mobile 1Password (zeroized immediately after issuing)."
                    : "Cold cache: paste encrypted Root CA PFX Base64 and passphrase from mobile 1Password (PFX will be cached encrypted for future passphrase-only renewals).")
                : (s.pfxCached
                    ? "Encrypted PFX cached on desktop — paste passphrase from mobile 1Password (zeroized immediately after signing)."
                    : "Cold cache: paste encrypted PFX/keystore Base64 and passphrase from mobile 1Password (PFX will be cached encrypted for future passphrase-only signing).");
            TextView noteView = label(
                cacheBanner,
                13,
                s.pfxCached ? ACCENT_EMERALD_TEXT : ACCENT_AMBER_TEXT,
                false
            );
            noteView.setPadding(dp(10), dp(8), dp(10), dp(8));
            noteView.setBackground(roundedBox(
                s.pfxCached ? ACCENT_EMERALD_SOFT : ACCENT_AMBER_BG,
                s.pfxCached ? ACCENT_EMERALD : ACCENT_AMBER_BORDER,
                1,
                10
            ));
            requestRowsContainer.addView(noteView, marginTopParams(6));
        } else if (credential) {
            addItemHintRow("Secret", OnePasswordHelper.formatReferenceSummary(pending.displayLabel, pending.reference), OnePasswordHelper.itemSearchHint(pending.displayLabel, pending.reference));
            addDetailRow("App (claimed)", pending.app, false);
            if (pending.callerChain != null && !pending.callerChain.isEmpty()) {
                addDetailRow("Caller chain", pending.callerChain, false);
            }
            addDetailRow("Purpose", pending.purpose, false);
            addDetailRow("Destination", pending.destination, false);
            addAccountRow(pending.account);
            addDetailRow("Provider state", pending.providerState, false);
            String note = pending.syntheticFixture
                ? "ISOLATED TEST: no vault read. Enter only teamy-fixture-input-v1 or choose Use Fixture Provider."
                : (supply
                    ? "Supply directly from mobile 1Password (no desktop Windows Hello), or approve desktop 1Password read."
                    : "Approves desktop 1Password read only. Does not unlock mobile 1Password.");
            TextView noteView = label(note, 13, ACCENT_BLUE_TEXT, false);
            noteView.setPadding(dp(10), dp(8), dp(10), dp(8));
            noteView.setBackground(roundedBox(ACCENT_BLUE_SOFT, ACCENT_BLUE, 1, 10));
            requestRowsContainer.addView(noteView, marginTopParams(6));
        } else {
            addDetailRow("Action", "Harmless preview · no vault or credential lease", false);
        }
    }

    private void addItemHintRow(String key, String value, final String searchHint) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.VERTICAL);
        row.setPadding(dp(10), dp(6), dp(10), dp(6));
        row.setBackground(roundedBox(BG_CANVAS, CARD_BORDER, 1, 8));
        LinearLayout top = horizontalRow();
        top.setGravity(Gravity.CENTER_VERTICAL);
        top.addView(label(key, 11, TEXT_MUTED, true), new LinearLayout.LayoutParams(0, -2, 1f));
        if (searchHint != null && !searchHint.isEmpty()) {
            TextView copyHint = pill("Copy item name", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT);
            copyHint.setOnClickListener(v -> {
                copyItemSearchHint(searchHint);
                Toast.makeText(this, "Copied item name for 1Password search", Toast.LENGTH_SHORT).show();
            });
            top.addView(copyHint);
        }
        row.addView(top);
        TextView v = label(value == null ? "" : value, 14, TEXT_PRIMARY, false);
        v.setTypeface(Typeface.MONOSPACE);
        row.addView(v);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(-1, -2);
        params.setMargins(0, dp(4), 0, 0);
        requestRowsContainer.addView(row, params);
    }

    private void addAccountRow(String account) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.VERTICAL);
        row.setPadding(dp(10), dp(6), dp(10), dp(6));
        row.setBackground(roundedBox(BG_CANVAS, CARD_BORDER, 1, 8));
        LinearLayout top = horizontalRow();
        top.setGravity(Gravity.CENTER_VERTICAL);
        top.addView(label("Account", 11, TEXT_MUTED, true), new LinearLayout.LayoutParams(0, -2, 1f));
        TextView toggle = pill(accountRevealed ? "Hide" : "Show", NEUTRAL_BG, CARD_BORDER, TEXT_PRIMARY);
        toggle.setOnClickListener(v -> {
            accountRevealed = !accountRevealed;
            render();
        });
        top.addView(toggle);
        row.addView(top);
        TextView v = label(OnePasswordHelper.formatAccountValue(account, accountRevealed), 14, accountRevealed ? TEXT_PRIMARY : TEXT_MUTED, false);
        if (accountRevealed) v.setTypeface(Typeface.MONOSPACE);
        row.addView(v);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(-1, -2);
        params.setMargins(0, dp(4), 0, 0);
        requestRowsContainer.addView(row, params);
    }

    private void addDetailRow(String key, String value, boolean monospace) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.VERTICAL);
        row.setPadding(dp(10), dp(6), dp(10), dp(6));
        row.setBackground(roundedBox(BG_CANVAS, CARD_BORDER, 1, 8));
        TextView k = label(key, 11, TEXT_MUTED, true);
        TextView v = label(value == null ? "" : value, 14, TEXT_PRIMARY, false);
        if (monospace) v.setTypeface(Typeface.MONOSPACE);
        row.addView(k);
        row.addView(v);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(-1, -2);
        params.setMargins(0, dp(4), 0, 0);
        requestRowsContainer.addView(row, params);
    }

    private void renderDurationPills(boolean visible, final String tier, long maxGrantSeconds) {
        if (!visible) {
            durationRow.setVisibility(View.GONE);
            durationHint.setVisibility(View.GONE);
            return;
        }
        List<ApprovalDuration> options = ApprovalDuration.availableForTier(tier, maxGrantSeconds);
        if (!options.contains(selectedDuration)) {
            selectedDuration = ApprovalDuration.ONCE_15M;
        }
        if (renderedDurationCap != maxGrantSeconds || !Objects.equals(renderedDurationTier, tier)) {
            durationRow.removeAllViews();
            int gap = dp(4);
            for (final ApprovalDuration option : options) {
                Button pill = new Button(this);
                pill.setText(option.labelForTier(tier));
                pill.setAllCaps(false);
                pill.setSingleLine(false);
                pill.setGravity(Gravity.CENTER);
                pill.setMinHeight(dp(44));
                pill.setMinimumHeight(dp(44));
                pill.setMinimumWidth(0);
                pill.setPadding(dp(8), dp(8), dp(8), dp(8));
                pill.setSaveEnabled(false);
                pill.setTag(option);
                pill.setOnClickListener(v -> {
                    selectedDuration = option;
                    styleDurationPills();
                    durationHint.setText(selectedDuration.subtitleForTier(tier));
                });
                LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
                params.setMargins(gap, gap, gap, gap);
                durationRow.addView(pill, params);
            }
            renderedDurationCap = maxGrantSeconds;
            renderedDurationTier = tier;
        }
        styleDurationPills();
        durationHint.setText(selectedDuration.subtitleForTier(tier));
        durationHint.setVisibility(View.VISIBLE);
        durationRow.setVisibility(options.size() > 1 ? View.VISIBLE : View.GONE);
    }

    private void styleDurationPills() {
        for (int i = 0; i < durationRow.getChildCount(); i++) {
            Button pill = (Button) durationRow.getChildAt(i);
            boolean active = selectedDuration.equals(pill.getTag());
            pill.setBackground(roundedBox(active ? ACCENT_BLUE : NEUTRAL_BG, 0, 0, 12));
            pill.setTextColor(active ? Color.WHITE : TEXT_PRIMARY);
        }
    }

    private void clearInput() {
        if (input != null) input.getText().clear();
    }

    private void clearPfxInput() {
        if (pfxInput != null) pfxInput.getText().clear();
    }

    private static String activeItemSearchHint(PhoneService.Pending pending) {
        if (pending == null) {
            return "";
        }
        if (pending.signing && pending.signingPayload != null) {
            String hint = OnePasswordHelper.itemSearchHint(
                pending.signingPayload.displayLabel,
                pending.signingPayload.pfxSecretRef
            );
            if (!hint.isEmpty()) {
                return hint;
            }
            return OnePasswordHelper.itemSearchHint(null, pending.signingPayload.passphraseSecretRef);
        }
        if (pending.credential) {
            return OnePasswordHelper.itemSearchHint(pending.displayLabel, pending.reference);
        }
        return "";
    }

    private static String activeOnePasswordOpenUri(PhoneService.Pending pending) {
        if (pending == null) {
            return null;
        }
        if (pending.signing && pending.signingPayload != null) {
            String uri = OnePasswordHelper.buildOpenItemUri(
                pending.signingPayload.account,
                pending.signingPayload.passphraseSecretRef,
                OnePasswordHelper.DEFAULT_ACCOUNT_HOST
            );
            if (uri != null) {
                return uri;
            }
            return OnePasswordHelper.buildOpenItemUri(
                pending.signingPayload.account,
                pending.signingPayload.pfxSecretRef,
                OnePasswordHelper.DEFAULT_ACCOUNT_HOST
            );
        }
        if (pending.credential) {
            return OnePasswordHelper.buildOpenItemUri(
                pending.account,
                pending.reference,
                OnePasswordHelper.DEFAULT_ACCOUNT_HOST
            );
        }
        return null;
    }

    private void copyItemSearchHint(String searchHint) {
        if (searchHint == null || searchHint.trim().isEmpty()) {
            return;
        }
        ClipboardManager clipboard = getSystemService(ClipboardManager.class);
        if (clipboard == null) {
            return;
        }
        ClipData clip = ClipData.newPlainText("1Password item name", searchHint.trim());
        clipboard.setPrimaryClip(clip);
    }

    private void openOnePasswordApp() {
        PhoneService.Pending pending = PhoneService.snapshot().pending;
        String searchHint = activeItemSearchHint(pending);
        String deepLinkUri = activeOnePasswordOpenUri(pending);
        openOnePasswordApp(deepLinkUri, searchHint);
    }

    private void openOnePasswordApp(String deepLinkUri, String searchHint) {
        PackageManager pm = getPackageManager();
        Intent deepLinkIntent = null;
        if (deepLinkUri != null && !deepLinkUri.isEmpty()) {
            Intent candidate = new Intent(Intent.ACTION_VIEW, Uri.parse(deepLinkUri));
            candidate.setPackage(OnePasswordHelper.ANDROID_PRIMARY_PACKAGE);
            candidate.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            if (candidate.resolveActivity(pm) != null) {
                deepLinkIntent = candidate;
            }
        }
        Intent launchIntent = null;
        for (String pkg : OnePasswordHelper.ANDROID_PACKAGE_CANDIDATES) {
            Intent candidate = pm.getLaunchIntentForPackage(pkg);
            if (candidate != null) {
                candidate.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                launchIntent = candidate;
                break;
            }
        }

        boolean hasHint = searchHint != null && !searchHint.trim().isEmpty();
        if (hasHint) {
            copyItemSearchHint(searchHint);
        }

        boolean launched = false;
        if (deepLinkIntent != null) {
            try {
                startActivity(deepLinkIntent);
                launched = true;
            } catch (RuntimeException ignored) {
                /* Fall back smoothly to launching the 1Password package directly. */
            }
        }
        if (!launched && launchIntent != null) {
            try {
                startActivity(launchIntent);
                launched = true;
            } catch (RuntimeException ignored) {
                /* Handled below with a clear toast. */
            }
        }

        if (launched) {
            String toastText = OnePasswordHelper.copiedAndOpeningToast(searchHint);
            if (toastText != null) {
                Toast.makeText(this, toastText, Toast.LENGTH_SHORT).show();
            }
            return;
        }
        if (hasHint) {
            Toast.makeText(
                this,
                "1Password app not found; copied '" + searchHint.trim() + "' for your password manager.",
                Toast.LENGTH_SHORT
            ).show();
        } else {
            Toast.makeText(this, "1Password app not found; copy secret from your password manager.", Toast.LENGTH_SHORT).show();
        }
    }

    private void pasteSecretFromClipboard() {
        CharSequence clipText = readClipboardText();
        if (clipText == null || clipText.length() == 0) {
            Toast.makeText(this, "Clipboard is empty", Toast.LENGTH_SHORT).show();
            return;
        }
        input.setText(clipText);
        input.setSelection(input.getText().length());
        Toast.makeText(this, "Pasted into field", Toast.LENGTH_SHORT).show();
    }

    private void pastePfxFromClipboard() {
        CharSequence clipText = readClipboardText();
        if (clipText == null || clipText.length() == 0) {
            Toast.makeText(this, "Clipboard is empty", Toast.LENGTH_SHORT).show();
            return;
        }
        pfxInput.setText(clipText);
        pfxInput.setSelection(pfxInput.getText().length());
        render();
        Toast.makeText(this, "PFX Base64 pasted", Toast.LENGTH_SHORT).show();
    }

    private CharSequence readClipboardText() {
        ClipboardManager clipboard = getSystemService(ClipboardManager.class);
        if (clipboard == null || !clipboard.hasPrimaryClip()) return null;
        ClipData clip = clipboard.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) return null;
        return clip.getItemAt(0).coerceToText(this);
    }

    private void send() {
        String id = selected;
        if (id == null) return;
        PhoneService.Pending pending = PhoneService.snapshot().pending;
        if (pending != null && pending.signing && pending.signingPayload != null && pending.id.equals(id)) {
            boolean requirePfx = !pending.signingPayload.pfxCached;
            CharSequence pfxText = (requirePfx || pfxExpandedByUser) ? pfxInput.getText() : null;
            try (SigningSupplyInput value = new SigningSupplyInput(input.getText(), pfxText, requirePfx)) {
                byte[] passphrase = value.takePassphrase();
                byte[] pfxBytes = value.takePfxBase64();
                clearInput();
                clearPfxInput();
                try {
                    getSystemService(AutofillManager.class).cancel();
                } catch (RuntimeException ignored) {
                    /* Best-effort autofill cancellation. */
                }
                if (!PhoneService.submitSigningSupply(id, passphrase, pfxBytes, selectedDuration)) {
                    statusDetail.setText("Signing request unavailable or PFX required; inputs cleared.");
                }
            } catch (Exception ignored) {
                clearInput();
                statusDetail.setText("Passphrase (and PFX Base64 if uncached) required; passphrase cleared.");
            }
            return;
        }
        try (ApprovalInput value = new ApprovalInput(input.getText())) {
            if (!CredentialInputHandoff.send(
                value,
                this::clearInput,
                () -> getSystemService(AutofillManager.class).cancel(),
                bytes -> PhoneService.supply(id, bytes)
            )) {
                statusDetail.setText("Request unavailable; value cleared.");
            }
        } catch (Exception ignored) {
            clearInput();
            statusDetail.setText("Unable to send. Value cleared; re-enter only while this request is live.");
        }
    }

    private void submit(String decision, ApprovalDuration duration) {
        String id = selected;
        if (id == null) return;
        PhoneService.Pending pending = PhoneService.snapshot().pending;
        boolean ok = (pending != null && pending.cosign && pending.id.equals(id))
            ? PhoneService.submitCosign(id, decision)
            : PhoneService.submit(id, decision, duration);
        if (!ok) statusDetail.setText("Request unavailable; wait for authoritative state.");
    }

    private void extendTimeout() {
        String id = selected;
        if (id == null) return;
        if (!PhoneService.submitExtend(id)) {
            statusDetail.setText("Maximum timeout reached or request unavailable.");
        }
        render();
    }

    private boolean isSecretInputUnmasked() {
        if (input == null || input.getVisibility() != View.VISIBLE) {
            return false;
        }
        return !(input.getTransformationMethod() instanceof PasswordTransformationMethod);
    }

    private boolean isScreenCaptureBlockedNow() {
        boolean secretNonEmpty = input != null && input.getText().length() > 0;
        boolean pfxNonEmpty = pfxInput != null && pfxInput.getText().length() > 0;
        return ScreenCapturePolicy.shouldBlockScreenshots(
            alwaysBlockScreenshots,
            secretNonEmpty,
            isSecretInputUnmasked(),
            pfxNonEmpty,
            accountRevealed
        );
    }

    private void syncScreenCaptureProtection() {
        boolean shouldBlock = isScreenCaptureBlockedNow();
        if (shouldBlock != flagSecureApplied) {
            if (shouldBlock) {
                getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
            } else {
                getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SECURE);
            }
            flagSecureApplied = shouldBlock;
        }
        if (settingsSheet != null && settingsSheet.isShowing() && settingsSheet.getWindow() != null) {
            if (shouldBlock) {
                settingsSheet.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
            } else {
                settingsSheet.getWindow().clearFlags(WindowManager.LayoutParams.FLAG_SECURE);
            }
        }
    }

    private void showSettingsSheet() {
        if (settingsSheet != null && settingsSheet.isShowing()) {
            settingsSheet.dismiss();
        }
        Dialog dialog = new Dialog(this);
        dialog.requestWindowFeature(Window.FEATURE_NO_TITLE);
        LinearLayout sheet = new LinearLayout(this);
        sheet.setOrientation(LinearLayout.VERTICAL);
        sheet.setPadding(dp(20), dp(12), dp(20), dp(22));
        GradientDrawable sheetBg = new GradientDrawable();
        sheetBg.setColor(Color.WHITE);
        float topRadius = dp(20);
        sheetBg.setCornerRadii(new float[]{topRadius, topRadius, topRadius, topRadius, 0f, 0f, 0f, 0f});
        sheet.setBackground(sheetBg);

        View handle = new View(this);
        handle.setBackground(roundedBox(CARD_BORDER, 0, 0, 999));
        LinearLayout.LayoutParams handleParams = new LinearLayout.LayoutParams(dp(40), dp(4));
        handleParams.gravity = Gravity.CENTER_HORIZONTAL;
        handleParams.setMargins(0, 0, 0, dp(12));
        sheet.addView(handle, handleParams);

        TextView heading = label("Display & Settings", 19, TEXT_PRIMARY, true);
        sheet.addView(heading);

        boolean blockingNow = isScreenCaptureBlockedNow();
        final TextView protectionBadge = pill(
            ScreenCapturePolicy.statusBadge(blockingNow, alwaysBlockScreenshots),
            blockingNow ? ACCENT_AMBER_BG : ACCENT_EMERALD_SOFT,
            blockingNow ? ACCENT_AMBER_BORDER : ACCENT_EMERALD,
            blockingNow ? ACCENT_AMBER_TEXT : ACCENT_EMERALD_TEXT
        );
        LinearLayout.LayoutParams badgeParams = new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT
        );
        badgeParams.setMargins(0, dp(8), 0, dp(6));
        sheet.addView(protectionBadge, badgeParams);

        final TextView protectionDesc = label(
            ScreenCapturePolicy.statusDescription(blockingNow, alwaysBlockScreenshots),
            13, TEXT_MUTED, false
        );
        sheet.addView(protectionDesc);

        LinearLayout toggleRow = horizontalRow();
        toggleRow.setGravity(Gravity.CENTER_VERTICAL);
        toggleRow.setPadding(dp(12), dp(12), dp(12), dp(12));
        toggleRow.setBackground(roundedBox(BG_CANVAS, CARD_BORDER, 1, 12));
        TextView toggleLabel = label("Block screenshots everywhere", 15, TEXT_PRIMARY, true);
        toggleRow.addView(toggleLabel, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        Switch alwaysSecureSwitch = new Switch(this);
        alwaysSecureSwitch.setChecked(alwaysBlockScreenshots);
        alwaysSecureSwitch.setSaveEnabled(false);
        alwaysSecureSwitch.setOnCheckedChangeListener((buttonView, isChecked) -> {
            alwaysBlockScreenshots = isChecked;
            getSharedPreferences(ScreenCapturePolicy.PREFS_NAME, MODE_PRIVATE)
                .edit()
                .putBoolean(ScreenCapturePolicy.KEY_ALWAYS_SECURE, isChecked)
                .apply();
            syncScreenCaptureProtection();
            boolean nowBlocking = isScreenCaptureBlockedNow();
            stylePill(
                protectionBadge,
                ScreenCapturePolicy.statusBadge(nowBlocking, alwaysBlockScreenshots),
                nowBlocking ? ACCENT_AMBER_BG : ACCENT_EMERALD_SOFT,
                nowBlocking ? ACCENT_AMBER_BORDER : ACCENT_EMERALD,
                nowBlocking ? ACCENT_AMBER_TEXT : ACCENT_EMERALD_TEXT
            );
            protectionDesc.setText(ScreenCapturePolicy.statusDescription(nowBlocking, alwaysBlockScreenshots));
            updateSettingsButtonLabels();
        });
        toggleRow.addView(alwaysSecureSwitch);
        sheet.addView(toggleRow, marginTopParams(12));

        boolean pairedNow = PhoneIdentity.paired(this);
        boolean pairingNow = pairing != null;
        BrokerScreenState.Screen currentScreen = screenState.screen(pairedNow, pairingNow);
        boolean showNavBtn = screenState.canReturnToConnected(pairedNow, pairingNow);

        LinearLayout quickRow = horizontalRow();
        if (showNavBtn) {
            boolean inServerBrowser = currentScreen == BrokerScreenState.Screen.SERVER_BROWSER;
            Button navBtn = styledButton(
                inServerBrowser ? "Back to Approvals" : "Servers & Setup",
                NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
                () -> {
                    if (inServerBrowser) {
                        screenState.returnToConnected(pairedNow, pairingNow);
                    } else {
                        screenState.openServerBrowser();
                    }
                    dialog.dismiss();
                    render();
                }
            );
            LinearLayout.LayoutParams qLeft = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
            qLeft.setMargins(0, dp(12), dp(4), 0);
            quickRow.addView(navBtn, qLeft);
        }
        Button copyDebugSheetBtn = styledButton(
            "Copy Debug Info", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            () -> {
                copySafeDebugInfo();
                dialog.dismiss();
            }
        );
        LinearLayout.LayoutParams qRight = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        qRight.setMargins(showNavBtn ? dp(4) : 0, dp(12), 0, 0);
        quickRow.addView(copyDebugSheetBtn, qRight);
        sheet.addView(quickRow, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));

        Button doneBtn = styledButton("Done", ACCENT_BLUE, Color.WHITE, 0, dialog::dismiss);
        sheet.addView(doneBtn, marginTopParams(12));

        dialog.setContentView(sheet);
        Window window = dialog.getWindow();
        if (window != null) {
            window.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            window.setGravity(Gravity.BOTTOM);
            window.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
            if (isScreenCaptureBlockedNow()) {
                window.addFlags(WindowManager.LayoutParams.FLAG_SECURE);
            }
        }
        settingsSheet = dialog;
        dialog.show();
    }

    private void copySafeDebugInfo() {
        String report = SafeDebugInfo.format(installedAppVersion, installedAppCode, PhoneService.snapshot().status, installedPrivateRelease)
            + "\n" + PairingDiagnostics.format(creationCount, pairingStage, lastPairingClose)
            + "\n" + (pairing == null ? lastPairingTiming : pairing.safeTiming());
        ClipboardManager clipboard = getSystemService(ClipboardManager.class);
        ClipData clip = ClipData.newPlainText("Teamy Broker safe debug info", report);
        PersistableBundle extras = new PersistableBundle();
        extras.putBoolean("android.content.extra.IS_SENSITIVE", true);
        clip.getDescription().setExtras(extras);
        clipboard.setPrimaryClip(clip);
        Toast.makeText(this, "Safe debug info copied", Toast.LENGTH_SHORT).show();
    }

    private void pair() {
        if (busy || pairing != null || PhoneService.snapshot().service != null) return;
        final PrivatePhoneConfig profile;
        try {
            profile = PhoneConfigStore.load(this);
            configPresent = true;
        } catch (Exception ignored) {
            configPresent = false;
            showConfigFeedback("Configure connection settings in Step 1 first.", true);
            render();
            return;
        }
        final String alias = PhoneIdentity.TLS_ALIAS;
        PairingClient channel = new PairingClient(alias, profile);
        channel.foreground(foreground);
        pairing = channel;
        busy = true;
        lastPairingFeedback = "";
        stage(PairingDiagnostics.Stage.CONNECTING);
        int epoch = generation;
        render();
        PairingForeground.start(this, channel, () -> actor.execute(() -> {
            try {
                ConnectionFailure.at(ConnectionFailure.Phase.PHONE_KEY, () -> PhoneIdentity.certificate(alias));
                channel.connect();
                runOnUiThread(() -> {
                    if (foreground && epoch == generation) {
                        busy = false;
                        stage(PairingDiagnostics.Stage.COMPARISON);
                        render();
                    }
                });
            } catch (Exception e) {
                final String failure;
                if (e instanceof ConnectionFailure) {
                    ConnectionFailure cf = (ConnectionFailure) e;
                    android.util.Log.w(
                        "TeamyBroker",
                        "Pairing preflight failed: phase=" + cf.phase.name() + " category=" + cf.category.name()
                    );
                    failure = "Hardware TLS key self-test unavailable · "
                        + cf.phase.name() + "/" + cf.category.name() + ". Saved identity retained.";
                } else if (e instanceof PairingFailureException) {
                    failure = ((PairingFailureException) e).userMessage();
                } else {
                    PairingFailureException classified = PairingFailureException.from(
                        PairingFailureException.Stage.CONNECT,
                        e
                    );
                    android.util.Log.w("TeamyBroker", classified.logLine());
                    failure = classified.userMessage();
                }
                runOnUiThread(() -> {
                    if (epoch == generation) {
                        closeReason(channel.closeReason());
                        setPairingFeedback(failure, true);
                        endPair();
                    }
                });
            }
        }), () -> {
            if (pairing == channel && epoch == generation) {
                closeReason(channel.closeReason());
                setPairingFeedback("Enable notifications, then pair again. Temporary pairing uses the approval connection notification.", true);
                endPair();
            }
        });
    }

    private void match() {
        PairingClient channel = pairing;
        if (channel == null || busy) return;
        busy = true;
        stage(PairingDiagnostics.Stage.CONFIRMING);
        int epoch = generation;
        render();
        actor.execute(() -> {
            try {
                channel.match();
                stage(PairingDiagnostics.Stage.ENROLLING);
                channel.enroll(this);
                runOnUiThread(() -> {
                    if (foreground && epoch == generation) {
                        closeReason(PairingDiagnostics.Close.ENROLLED);
                        screenState.onPairingEnrolled();
                        setPairingFeedback("Paired successfully ✓ Connecting to desktop and registering your hardware co-signer…", false);
                        endPair();
                        loadCosignerIdentity();
                    }
                });
            } catch (Exception e) {
                final String failure;
                if (e instanceof PairingFailureException) {
                    failure = ((PairingFailureException) e).userMessage();
                } else {
                    PairingFailureException classified = PairingFailureException.from(
                        PairingFailureException.Stage.ENROLL,
                        e
                    );
                    android.util.Log.w("TeamyBroker", classified.logLine());
                    failure = classified.userMessage();
                }
                runOnUiThread(() -> {
                    if (epoch == generation) {
                        closeReason(channel.closeReason());
                        setPairingFeedback(failure, true);
                        endPair();
                    }
                });
            } finally {
                channel.destroyEngine();
            }
        });
    }

    private void endPair() {
        generation++;
        PairingClient channel = pairing;
        pairing = null;
        if (channel != null) {
            PairingForeground.finish(channel);
            channel.close();
            lastPairingTiming = channel.safeTiming();
            actor.execute(channel::destroyEngine);
        }
        busy = false;
        render();
    }

    // --- Pure Android SDK View Builders ---

    private int dp(int value) {
        return Math.round(value * density);
    }

    private LinearLayout card(LinearLayout parent) {
        LinearLayout view = new LinearLayout(this);
        view.setOrientation(LinearLayout.VERTICAL);
        int pad = dp(18);
        view.setPadding(pad, pad, pad, pad);
        view.setBackground(roundedBox(Color.WHITE, CARD_BORDER, 1, 16));
        view.setElevation(dp(2));
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(-1, -2);
        params.setMargins(0, dp(6), 0, dp(6));
        parent.addView(view, params);
        return view;
    }

    private LinearLayout horizontalRow() {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setBaselineAligned(false);
        return row;
    }

    private LinearLayout.LayoutParams marginTopParams(int topDp) {
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(-1, -2);
        params.setMargins(0, dp(topDp), 0, 0);
        return params;
    }

    private GradientDrawable roundedBox(int fill, int strokeColor, int strokeDp, int radiusDp) {
        GradientDrawable bg = new GradientDrawable();
        bg.setColor(fill);
        bg.setCornerRadius(dp(radiusDp));
        if (strokeDp > 0 && strokeColor != 0) {
            bg.setStroke(dp(strokeDp), strokeColor);
        }
        return bg;
    }

    private TextView label(String text, int sizeSp, int color, boolean bold) {
        TextView view = new TextView(this);
        view.setText(text);
        view.setTextSize(sizeSp);
        view.setTextColor(color);
        if (bold) view.setTypeface(null, Typeface.BOLD);
        view.setSaveEnabled(false);
        return view;
    }

    private TextView pill(String text, int fill, int border, int textColor) {
        TextView view = new TextView(this);
        view.setTextSize(12);
        view.setTypeface(null, Typeface.BOLD);
        view.setPadding(dp(10), dp(4), dp(10), dp(4));
        view.setSaveEnabled(false);
        stylePill(view, text, fill, border, textColor);
        return view;
    }

    private void stylePill(TextView view, String text, int fill, int border, int textColor) {
        view.setText(text);
        view.setTextColor(textColor);
        view.setBackground(roundedBox(fill, border, border == 0 ? 0 : 1, 999));
    }

    private Button styledButton(String text, int fill, int textColor, int borderColor, Runnable action) {
        Button button = new Button(this);
        button.setText(text);
        button.setTextColor(textColor);
        button.setTextSize(14);
        button.setTypeface(null, Typeface.BOLD);
        button.setAllCaps(false);
        button.setSingleLine(false);
        button.setGravity(Gravity.CENTER);
        button.setMinHeight(dp(44));
        button.setMinimumHeight(dp(44));
        button.setPadding(dp(14), dp(12), dp(14), dp(12));
        button.setBackground(roundedBox(fill, borderColor, borderColor == 0 ? 0 : 1, 12));
        button.setOnClickListener(v -> action.run());
        button.setSaveEnabled(false);
        return button;
    }

    private EditText profileInput(String hint) {
        EditText view = new EditText(this);
        view.setHint(hint);
        view.setSingleLine(true);
        view.setSaveEnabled(false);
        view.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
        view.setImeOptions(EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING);
        styleInput(view);
        return view;
    }

    private void styleInput(EditText view) {
        view.setTextSize(14);
        view.setTextColor(TEXT_PRIMARY);
        view.setHintTextColor(TEXT_MUTED);
        view.setPadding(dp(12), dp(12), dp(12), dp(12));
        view.setBackground(roundedBox(BG_CANVAS, CARD_BORDER, 1, 10));
    }

    private void addDivider(LinearLayout parent) {
        View divider = new View(this);
        divider.setBackgroundColor(CARD_BORDER);
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(-1, dp(1));
        params.setMargins(0, dp(16), 0, dp(16));
        parent.addView(divider, params);
    }

    @Override
    protected void onResume() {
        super.onResume();
        foreground = true;
        if (pairing != null) pairing.foreground(true);
        viewport.resume();
        lifecycle();
        ui.post(refresh);
    }

    @Override
    protected void onPause() {
        foreground = false;
        if (pairing != null) pairing.foreground(false);
        viewport.pause();
        clearInput();
        if (input != null) {
            try {
                getSystemService(AutofillManager.class).cancel();
            } catch (RuntimeException ignored) {
                /* Input is already cleared; finish lifecycle cleanup. */
            }
        }
        ui.removeCallbacks(refresh);
        if (pairing != null && !PairingContinuation.retainComparison(pairing.live(), pairing.comparison != null, busy)) {
            closeReason(pairingStage == PairingDiagnostics.Stage.CONFIRMING || pairingStage == PairingDiagnostics.Stage.ENROLLING
                ? PairingDiagnostics.Close.PAUSE_CONFIRMING
                : PairingDiagnostics.Close.PAUSE_UNREADY);
            endPair();
        }
        lifecycle();
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        if (settingsSheet != null && settingsSheet.isShowing()) {
            settingsSheet.dismiss();
        }
        settingsSheet = null;
        clearInput();
        clearPfxInput();
        ui.removeCallbacks(refresh);
        if (pairing != null) {
            closeReason(PairingDiagnostics.Close.ACTIVITY_DESTROYED);
            endPair();
        }
        lifecycle();
        actor.shutdown();
        super.onDestroy();
    }

    @Override
    public void onSaveInstanceState(Bundle out) {
        /* No comparison/request/decision restoration. */
    }
}
