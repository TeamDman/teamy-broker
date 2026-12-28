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

    private final ExecutorService actor = Executors.newSingleThreadExecutor();
    private final Handler ui = new Handler(Looper.getMainLooper());

    private float density;
    private TextView statusPill, statusDetail, requestBadge, requestCountdown, requestStarted, requestExtensionBadge, requestIdle, durationHint, pfxStatusNote;
    private TextView step1Badge, configStatus, pairingHeadline, comparisonCodeView, cosignerInfo;
    private LinearLayout notificationBanner, approvalCard, requestTimingRow, requestRowsContainer, durationRow, actionRow;
    private LinearLayout pfxContainer, supplyHelperRow, bottomDock;
    private LinearLayout setupCard, manualFieldsContainer, comparisonCard, comparisonButtonRow;
    private Button connectionToggle, settingsButton, setupToggle, manualToggle, pfxToggle, pastePfx, openOnePassword, pasteSecret;
    private Button pair, replace, match, reject, approve, extendTimeout, deny, cancel, send, autofill, copyCosignerSpki;
    private EditText input, pfxInput, connectionStringInput;

    private volatile String cachedCosignerSpki;
    private volatile boolean configPresent;
    private boolean setupExpandedByUser;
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

        ScrollView scroll = new ScrollView(this);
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

        buildHeaderCard(root, installedAppVersion, installedAppCode, installedPrivateRelease);
        buildApprovalCard(root);
        buildSetupToggleAndCard(root, installedAppVersion, installedAppCode, installedPrivateRelease);

        setupExpandedByUser = !PhoneIdentity.paired(this);
        handleDeepLink(getIntent());
        loadInitialConfigState();
        loadCosignerIdentity();
        render();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        handleDeepLink(intent);
        render();
    }

    private void buildHeaderCard(LinearLayout root, String appVersion, long appCode, boolean privateRelease) {
        LinearLayout card = card(root);

        LinearLayout topRow = horizontalRow();
        topRow.setGravity(Gravity.CENTER_VERTICAL);
        TextView brand = label("TEAMY BROKER", 13, ACCENT_BLUE, true);
        LinearLayout.LayoutParams brandParams = new LinearLayout.LayoutParams(0, -2, 1f);
        topRow.addView(brand, brandParams);

        TextView versionBadge = pill(
            "v" + appVersion + (privateRelease ? " · PRIVATE RELEASE" : " · NO VAULT"),
            NEUTRAL_BG, CARD_BORDER, TEXT_MUTED
        );
        topRow.addView(versionBadge);
        card.addView(topRow);

        TextView title = label("Desktop Approvals", 26, TEXT_PRIMARY, true);
        title.setPadding(0, dp(4), 0, dp(8));
        card.addView(title);

        LinearLayout pillRow = horizontalRow();
        pillRow.setGravity(Gravity.CENTER_VERTICAL);
        statusPill = pill("Checking status…", NEUTRAL_BG, CARD_BORDER, TEXT_MUTED);
        pillRow.addView(statusPill);
        card.addView(pillRow);

        statusDetail = label("Checking paired desktop…", 14, TEXT_MUTED, false);
        statusDetail.setPadding(0, dp(8), 0, dp(4));
        card.addView(statusDetail);

        notificationBanner = new LinearLayout(this);
        notificationBanner.setOrientation(LinearLayout.VERTICAL);
        notificationBanner.setPadding(dp(12), dp(10), dp(12), dp(10));
        notificationBanner.setBackground(roundedBox(ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, 1, 12));
        LinearLayout.LayoutParams bannerParams = new LinearLayout.LayoutParams(-1, -2);
        bannerParams.setMargins(0, dp(8), 0, dp(4));
        TextView bannerText = label(
            "Notifications are disabled. Enable them so approval requests and the background connection stay active.",
            13, ACCENT_AMBER_TEXT, false
        );
        notificationBanner.addView(bannerText);
        Button enableBannerBtn = styledButton(
            "Enable Notifications", ACCENT_AMBER_BORDER, Color.WHITE, 0, () -> notifications.enable()
        );
        LinearLayout.LayoutParams bannerBtnParams = new LinearLayout.LayoutParams(-1, -2);
        bannerBtnParams.setMargins(0, dp(8), 0, 0);
        notificationBanner.addView(enableBannerBtn, bannerBtnParams);
        notificationBanner.setVisibility(View.GONE);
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

        LinearLayout row = horizontalRow();
        row.setPadding(dp(14), dp(10), dp(14), dp(10));
        row.setGravity(Gravity.CENTER_VERTICAL);

        connectionToggle = styledButton(
            "Start Connection", ACCENT_BLUE, Color.WHITE, 0, this::toggleApprovalConnection
        );
        LinearLayout.LayoutParams connParams = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1.35f);
        connParams.setMargins(0, 0, dp(6), 0);
        row.addView(connectionToggle, connParams);

        settingsButton = styledButton(
            "Settings", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER, this::showSettingsSheet
        );
        LinearLayout.LayoutParams settingsParams = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        settingsParams.setMargins(dp(4), 0, 0, 0);
        row.addView(settingsButton, settingsParams);

        dock.addView(row, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return dock;
    }

    private void buildApprovalCard(LinearLayout root) {
        approvalCard = card(root);

        LinearLayout headerRow = horizontalRow();
        headerRow.setGravity(Gravity.CENTER_VERTICAL);
        requestBadge = pill("IDLE", NEUTRAL_BG, CARD_BORDER, TEXT_MUTED);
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

        requestIdle = label(
            "All caught up. New desktop approval and update co-sign requests appear here automatically.",
            15, TEXT_MUTED, false
        );
        requestIdle.setPadding(0, dp(12), 0, dp(4));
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
        openOnePassword.setPadding(dp(8), dp(10), dp(8), dp(10));
        autofill = styledButton(
            "Autofill", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            () -> getSystemService(AutofillManager.class).requestAutofill(input)
        );
        autofill.setPadding(dp(8), dp(10), dp(8), dp(10));
        pasteSecret = styledButton(
            "Paste", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            this::pasteSecretFromClipboard
        );
        pasteSecret.setPadding(dp(8), dp(10), dp(8), dp(10));
        LinearLayout.LayoutParams thirdLeft = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        thirdLeft.setMargins(0, dp(4), dp(3), 0);
        LinearLayout.LayoutParams thirdMid = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        thirdMid.setMargins(dp(3), dp(4), dp(3), 0);
        LinearLayout.LayoutParams thirdRight = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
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

        TextView footnote = label(
            "Phone supply is always explicit. No automatic op:// lookup. Encrypted PFX blobs never store passphrases; passphrases are zeroized immediately after signing.",
            12, TEXT_MUTED, false
        );
        footnote.setPadding(0, dp(10), 0, 0);
        approvalCard.addView(footnote);
    }

    private void buildSetupToggleAndCard(
        LinearLayout root,
        final String appVersion,
        final long appCode,
        final boolean privateRelease
    ) {
        setupToggle = styledButton(
            "Setup, Pairing & Device Settings", Color.WHITE, TEXT_PRIMARY, CARD_BORDER,
            () -> {
                setupExpandedByUser = !setupExpandedByUser;
                render();
            }
        );
        LinearLayout.LayoutParams toggleParams = new LinearLayout.LayoutParams(-1, -2);
        toggleParams.setMargins(0, dp(6), 0, dp(4));
        root.addView(setupToggle, toggleParams);

        setupCard = card(root);

        // --- Step 1: Connect to Desktop ---
        LinearLayout step1Header = horizontalRow();
        step1Header.setGravity(Gravity.CENTER_VERTICAL);
        step1Header.addView(pill("STEP 1", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT));
        TextView step1Title = label("Connect to Desktop", 18, TEXT_PRIMARY, true);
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
        TextView step2Title = label("Pair with Desktop", 18, TEXT_PRIMARY, true);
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
            "Replace Phone Identity (Stop Connection First)", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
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
        TextView step3Title = label("Hardware Co-Signer & Advanced", 18, TEXT_PRIMARY, true);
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
        Button copyDebugBtn = styledButton("Copy Debug Info", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER, () -> {
            String report = SafeDebugInfo.format(appVersion, appCode, PhoneService.snapshot().status, privateRelease)
                + "\n" + PairingDiagnostics.format(creationCount, pairingStage, lastPairingClose)
                + "\n" + (pairing == null ? lastPairingTiming : pairing.safeTiming());
            ClipboardManager clipboard = getSystemService(ClipboardManager.class);
            ClipData clip = ClipData.newPlainText("Teamy Broker safe debug info", report);
            PersistableBundle extras = new PersistableBundle();
            extras.putBoolean("android.content.extra.IS_SENSITIVE", true);
            clip.getDescription().setExtras(extras);
            clipboard.setPrimaryClip(clip);
            Toast.makeText(this, "Safe debug info copied", Toast.LENGTH_SHORT).show();
        });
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
            stopService(new Intent(this, PhoneService.class));
            actor.execute(() -> {
                try {
                    PhoneIdentity.forget(this);
                    cachedCosignerSpki = null;
                    runOnUiThread(() -> {
                        setupExpandedByUser = true;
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
            showConfigFeedback("Stop active pairing and the approval connection before changing settings.", true);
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
            showConfigFeedback("Stop active pairing and the approval connection before changing settings.", true);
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

    private void handleDeepLink(Intent intent) {
        if (intent == null) return;
        String rawUri = intent.getDataString();
        if (!ConnectionDeepLink.isDeepLink(rawUri)) return;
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
                    setupExpandedByUser = true;
                    showConfigFeedback(decision.message, false);
                    Toast.makeText(this, "Connection string applied from link", Toast.LENGTH_SHORT).show();
                } catch (Exception rejected) {
                    setupExpandedByUser = true;
                    showConfigWarning(ConnectionDeepLink.FEEDBACK_ALREADY_PAIRED);
                }
                break;
            case ALREADY_PAIRED:
                setupExpandedByUser = true;
                showConfigWarning(decision.message);
                break;
            case BUSY:
            case REJECTED:
                setupExpandedByUser = true;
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

    private void toggleApprovalConnection() {
        if (PhoneService.snapshot().service != null) {
            stopService(new Intent(this, PhoneService.class));
            return;
        }
        try {
            PhoneConfigStore.load(this);
            configPresent = true;
        } catch (Exception unavailable) {
            configPresent = false;
            setupExpandedByUser = true;
            showConfigFeedback("Configure connection settings in Step 1 first.", true);
            render();
            return;
        }
        NotificationManager manager = getSystemService(NotificationManager.class);
        if (!manager.areNotificationsEnabled()
            || (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED)) {
            notifications.enable();
            statusDetail.setText("Enable notifications, then tap Start Approval Connection again.");
            return;
        }
        NotificationChannel channel = manager.getNotificationChannel("approval-connection");
        if (channel != null && channel.getImportance() == NotificationManager.IMPORTANCE_NONE) {
            statusDetail.setText("Approval connection channel is blocked; enable it in Android notification settings.");
            return;
        }
        try {
            startForegroundService(new Intent(this, PhoneService.class).setAction("start"));
        } catch (Exception e) {
            statusDetail.setText("Open this screen and enable notifications before starting.");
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
        PhoneService.State serviceState = PhoneService.snapshot();
        boolean serviceRunning = serviceState.service != null;
        boolean connected = serviceRunning && serviceState.status != null && serviceState.status.startsWith("Connected");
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

        // Top status pill & connection button
        if (pairing != null) {
            stylePill(statusPill, "Pairing active", ACCENT_INDIGO_BG, ACCENT_BLUE, ACCENT_INDIGO_TEXT);
            statusDetail.setText("Verify the 4-group comparison code in Step 2 below.");
        } else if (!paired) {
            if (configPresent) {
                stylePill(statusPill, "2. Ready to pair", ACCENT_BLUE_SOFT, ACCENT_BLUE, ACCENT_BLUE_TEXT);
                statusDetail.setText("Run `teamy-broker phone wizard` on desktop, then tap Pair Phone in Step 2.");
            } else {
                stylePill(statusPill, "1. Setup needed", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
                statusDetail.setText("Paste your desktop connection string in Step 1 below.");
            }
        } else if (connected) {
            stylePill(statusPill, "Connected · Listening", ACCENT_EMERALD_SOFT, ACCENT_EMERALD, ACCENT_EMERALD_TEXT);
            statusDetail.setText(serviceState.status);
        } else {
            stylePill(statusPill, "Paired · Disconnected", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
            statusDetail.setText(serviceState.status);
        }

        notificationBanner.setVisibility(notificationsReady() ? View.GONE : View.VISIBLE);

        connectionToggle.setVisibility(paired ? View.VISIBLE : View.GONE);
        if (serviceRunning) {
            connectionToggle.setText("Stop Connection");
            connectionToggle.setBackground(roundedBox(DANGER_BG, DANGER_BORDER, 1, 12));
            connectionToggle.setTextColor(DANGER_TEXT);
            connectionToggle.setEnabled(true);
        } else {
            connectionToggle.setText("Start Approval Connection");
            connectionToggle.setBackground(roundedBox(ACCENT_BLUE, 0, 0, 12));
            connectionToggle.setTextColor(Color.WHITE);
            connectionToggle.setEnabled(!busy && pairing == null && paired);
        }

        // Step 1 status badge
        if (configPresent) {
            stylePill(step1Badge, "Configured ✓", ACCENT_EMERALD_SOFT, ACCENT_EMERALD, ACCENT_EMERALD_TEXT);
        } else {
            stylePill(step1Badge, "Required", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
        }

        // Active Request Card (prominently below header when paired)
        approvalCard.setVisibility(paired ? View.VISIBLE : View.GONE);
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
        styleApprovalCard(cosign, signing && pending.signingPayload.isTier1(), signing && !pending.signingPayload.isTier1());

        long remainingMs = available ? Math.max(0L, pending.deadline - SystemClock.elapsedRealtime()) : 0L;
        if (!available) {
            stylePill(requestBadge, "IDLE", NEUTRAL_BG, CARD_BORDER, TEXT_MUTED);
            requestCountdown.setVisibility(View.GONE);
            requestTimingRow.setVisibility(View.GONE);
            requestIdle.setVisibility(View.VISIBLE);
            requestRowsContainer.setVisibility(View.GONE);
            renderedRequestKey = "";
        } else {
            requestIdle.setVisibility(View.GONE);
            requestRowsContainer.setVisibility(View.VISIBLE);
            requestTimingRow.setVisibility(View.VISIBLE);
            if (cosign) {
                stylePill(requestBadge, "SERVICE UPDATE CO-SIGN (HARDWARE KEY)", ACCENT_AMBER_BG, ACCENT_AMBER_BORDER, ACCENT_AMBER_TEXT);
            } else if (signing) {
                if (pending.signingPayload.isTier1()) {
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
                boolean warm = cosign || (signing && pending.signingPayload.isTier1());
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
        supplyHelperRow.setVisibility(supply && !waiting && !(credential && pending.syntheticFixture) ? View.VISIBLE : View.GONE);
        send.setVisibility(supply ? View.VISIBLE : View.GONE);
        send.setEnabled(supply && !waiting);
        send.setText(signing
            ? (pending.signingPayload.pfxCached && !pfxExpandedByUser
                ? "Sign with Passphrase (Phone)"
                : "Sign with PFX & Passphrase (Phone)")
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
        settingsButton.setText(flagSecureApplied ? "Settings · Locked" : "Settings");

        // Guided Setup & Pairing Card visibility (always expanded when unpaired; collapsible when paired)
        boolean showSetup = !paired || pairing != null || setupExpandedByUser;
        setupToggle.setVisibility(paired ? View.VISIBLE : View.GONE);
        setupToggle.setText(showSetup
            ? "▾ Setup, Pairing & Device Settings"
            : "▸ Setup, Pairing & Device Settings");
        setupCard.setVisibility(showSetup ? View.VISIBLE : View.GONE);

        // Step 2 pairing buttons & Comparison Card
        pair.setVisibility(paired ? View.GONE : View.VISIBLE);
        replace.setVisibility(paired ? View.VISIBLE : View.GONE);
        pair.setEnabled(!busy && pairing == null && !paired && !serviceRunning);
        replace.setEnabled(!busy && pairing == null && paired && !serviceRunning);
        match.setEnabled(!busy && pairing != null && pairing.comparison != null);
        reject.setEnabled(pairing != null);

        renderComparisonCard();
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
            addDetailRow("Caller", s.requestingApp + " (PID " + s.connectedProcessId + ")", false);
            if (s.callerChain != null && !s.callerChain.isEmpty()) {
                addDetailRow("Caller chain", s.callerChain, false);
            }
            addDetailRow("Purpose", s.purpose, false);
            addAccountRow(s.account);
            String cacheBanner = s.pfxCached
                ? "Encrypted PFX cached on desktop — paste passphrase from mobile 1Password (zeroized immediately after signing)."
                : "Cold cache: paste encrypted PFX/keystore Base64 and passphrase from mobile 1Password (PFX will be cached encrypted for future passphrase-only signing).";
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
                ClipData clip = ClipData.newPlainText("1Password item name", searchHint);
                getSystemService(ClipboardManager.class).setPrimaryClip(clip);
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
        durationRow.setVisibility(View.VISIBLE);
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

    private void openOnePasswordApp() {
        PackageManager pm = getPackageManager();
        for (String pkg : OnePasswordHelper.ANDROID_PACKAGE_CANDIDATES) {
            Intent launch = pm.getLaunchIntentForPackage(pkg);
            if (launch != null) {
                launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                startActivity(launch);
                return;
            }
        }
        Toast.makeText(this, "1Password app not found; copy secret from your password manager.", Toast.LENGTH_SHORT).show();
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
            settingsButton.setText(flagSecureApplied ? "Settings · Locked" : "Settings");
        });
        toggleRow.addView(alwaysSecureSwitch);
        sheet.addView(toggleRow, marginTopParams(12));

        LinearLayout quickRow = horizontalRow();
        Button toggleSetupBtn = styledButton(
            setupExpandedByUser ? "Hide Setup & Pairing" : "Setup & Pairing",
            NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            () -> {
                setupExpandedByUser = !setupExpandedByUser;
                dialog.dismiss();
                render();
            }
        );
        Button copyDebugSheetBtn = styledButton(
            "Copy Debug Info", NEUTRAL_BG, TEXT_PRIMARY, CARD_BORDER,
            () -> {
                copySafeDebugInfo();
                dialog.dismiss();
            }
        );
        LinearLayout.LayoutParams qLeft = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        qLeft.setMargins(0, dp(12), dp(4), 0);
        LinearLayout.LayoutParams qRight = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        qRight.setMargins(dp(4), dp(12), 0, 0);
        quickRow.addView(toggleSetupBtn, qLeft);
        quickRow.addView(copyDebugSheetBtn, qRight);
        sheet.addView(quickRow, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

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
                        setupExpandedByUser = false;
                        setPairingFeedback("Paired successfully ✓ Tap Start Approval Connection above to connect and register your hardware co-signer.", false);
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
