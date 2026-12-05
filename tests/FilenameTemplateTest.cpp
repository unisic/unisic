#include <QtTest>
#include "FilenameTemplate.h"

// The save-name template feeds both the settings preview and the real save —
// a token that expands differently between them (or an illegal filename char
// slipping through) means the file on disk is not what the UI promised.
class FilenameTemplateTest : public QObject
{
    Q_OBJECT

    // Fixed clock so expansions are deterministic.
    const QDateTime now{QDate(2026, 7, 18), QTime(9, 5, 3)};

private slots:
    void emptyFallsBackToDefault()
    {
        QCOMPARE(FilenameTemplate::expand(QString(), 1, now),
                 QStringLiteral("Unisic_2026-07-18_09-05-03"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("   "), 1, now),
                 QStringLiteral("Unisic_2026-07-18_09-05-03"));
    }

    void replayStampExpands()
    {
        const QDate d(2026, 7, 18);
        QCOMPARE(FilenameTemplate::expandStamp(QStringLiteral("Unisic · %game% · %date%"),
                                               QStringLiteral("Hades II"), d),
                 QStringLiteral("Unisic · Hades II · 2026-07-18"));
        QCOMPARE(FilenameTemplate::expandStamp(QStringLiteral("%date% - %game%"), QString(), d),
                 QStringLiteral("2026-07-18"));
        QCOMPARE(FilenameTemplate::expandStamp(QStringLiteral("Unisic · %game% · %date%"), QString(), d),
                 QStringLiteral("Unisic · 2026-07-18"));
        QCOMPARE(FilenameTemplate::expandStamp(QStringLiteral("%game%"), QString(), d), QString());
        QCOMPARE(FilenameTemplate::expandStamp(QStringLiteral("Unisic"), QString(), d),
                 QStringLiteral("Unisic"));
        QCOMPARE(FilenameTemplate::expandStamp(QStringLiteral("https://twitch.tv/me - %game%"), QString(), d),
                 QStringLiteral("https://twitch.tv/me"));
        // Only the separator beside the missing game goes, not the text's own.
        QCOMPARE(FilenameTemplate::expandStamp(QStringLiteral("--LIVE-- %game% - %date%"), QString(), d),
                 QStringLiteral("--LIVE-- 2026-07-18"));
    }

    void tokensExpand()
    {
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("%date%"), 1, now),
                 QStringLiteral("2026-07-18"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("%time%"), 1, now),
                 QStringLiteral("09-05-03"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("%datetime%"), 1, now),
                 QStringLiteral("2026-07-18_09-05-03"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("%unix%"), 1, now),
                 QString::number(now.toSecsSinceEpoch()));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("shot_%i%"), 42, now),
                 QStringLiteral("shot_42"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("x"), -7, now),
                 QStringLiteral("x")); // counter unused when template has no %i%
    }

    void datetimeSurvivesDateReplacement()
    {
        // %date% is replaced first; "%datetime%" must not come out as
        // "2026-07-18time%" (the token contains "%date" but not "%date%").
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("%datetime%"), 1, now),
                 QStringLiteral("2026-07-18_09-05-03"));
    }

    void randToken()
    {
        const QString a = FilenameTemplate::expand(QStringLiteral("%rand%"), 1, now);
        QCOMPARE(a.size(), 8);
        QVERIFY(QRegularExpression(QStringLiteral("[0-9a-f]{8}")).match(a).hasMatch());
        // UUID-backed: two expansions must not collide.
        QVERIFY(a != FilenameTemplate::expand(QStringLiteral("%rand%"), 1, now));
    }

    void illegalCharsReplaced()
    {
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("a/b\\c:d*e?f\"g<h>i|j"), 1, now),
                 QStringLiteral("a_b_c_d_e_f_g_h_i_j"));
    }

    void hiddenAndTrailingNamesRejected()
    {
        // A leading dot would save the capture as a hidden file the user
        // cannot find; trailing dots and spaces break FAT and Samba shares.
        QCOMPARE(FilenameTemplate::expand(QStringLiteral(".shot"), 1, now),
                 QStringLiteral("shot"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("...shot"), 1, now),
                 QStringLiteral("shot"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("shot."), 1, now),
                 QStringLiteral("shot"));
        // Mixed run: trimmed() runs before expansion and cannot see this.
        QCOMPARE(FilenameTemplate::expand(QStringLiteral(". %date%"), 1, now),
                 QStringLiteral("2026-07-18"));
        // Dots inside the name are ordinary characters and stay put.
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("v1.2 shot"), 1, now),
                 QStringLiteral("v1.2 shot"));
        // Nothing left over means a name, never an empty one.
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("..."), 1, now),
                 QStringLiteral("Unisic"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("/"), 1, now),
                 QStringLiteral("_"));
    }

    void windowsDeviceNamesEscaped()
    {
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("nul"), 1, now), QStringLiteral("_nul"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("COM1.x"), 1, now), QStringLiteral("_COM1.x"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("Lpt¹"), 1, now), QStringLiteral("_Lpt¹"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("console"), 1, now), QStringLiteral("console"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("COM10"), 1, now), QStringLiteral("COM10"));
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("aux_%i%"), 3, now), QStringLiteral("aux_3"));
    }

    void unknownTokensPassThrough()
    {
        QCOMPARE(FilenameTemplate::expand(QStringLiteral("%width%_%height%"), 1, now),
                 QStringLiteral("%width%_%height%"));
    }

    // The settings field offers help()'s list as clickable chips and paints its
    // pattern as pills. Both are a promise that the token does something, so
    // every entry has to be one expand() actually replaces, and one the pattern
    // matches whole - a token the chip types and the pattern misses goes in and
    // then refuses to be drawn as a variable.
    void offeredTokensExpand()
    {
        const QVariantMap help = FilenameTemplate::help();
        const QRegularExpression re(help.value(QStringLiteral("pattern")).toString());
        QVERIFY(re.isValid());
        const QVariantList vars = help.value(QStringLiteral("vars")).toList();
        QVERIFY(!vars.isEmpty());
        for (const QVariant &v : vars) {
            const QVariantMap var = v.toMap();
            const QString token = var.value(QStringLiteral("token")).toString();
            QVERIFY2(!var.value(QStringLiteral("label")).toString().isEmpty(),
                     qPrintable(token + " has no label"));
            const QRegularExpressionMatch m = re.match(token);
            QVERIFY2(m.hasMatch() && m.captured(0) == token,
                     qPrintable("pattern misses " + token));
            // Wrapped in a prefix expand() cannot strip: %i% expands to "0" at
            // counter 0, and a bare token expanding to nothing would fall back
            // to the default name instead of failing here.
            QVERIFY2(!FilenameTemplate::expand(QStringLiteral("shot_") + token, 7, now)
                          .contains(token),
                     qPrintable(token + " is offered but not substituted"));
        }
    }

    // The pills come from that pattern too, so it must not claim a half-typed
    // or invented token is one - that is what unknownTokensPassThrough leaves
    // in the file name verbatim.
    void patternRejectsNonTokens()
    {
        const QRegularExpression re(FilenameTemplate::help()
                                        .value(QStringLiteral("pattern")).toString());
        for (const QString &s : {QStringLiteral("%dat"), QStringLiteral("%width%"),
                                 QStringLiteral("date"), QStringLiteral("%%")})
            QVERIFY2(!re.match(s).hasMatch(), qPrintable(s + " matched as a token"));
    }

    void extensionMapping()
    {
        QCOMPARE(FilenameTemplate::extensionFor(QStringLiteral("png")), QStringLiteral("png"));
        QCOMPARE(FilenameTemplate::extensionFor(QStringLiteral("PNG")), QStringLiteral("png"));
        QCOMPARE(FilenameTemplate::extensionFor(QStringLiteral("jpeg")), QStringLiteral("jpg"));
        QCOMPARE(FilenameTemplate::extensionFor(QStringLiteral("JPEG")), QStringLiteral("jpg"));
        QCOMPARE(FilenameTemplate::extensionFor(QStringLiteral("jpg")), QStringLiteral("jpg"));
        QCOMPARE(FilenameTemplate::extensionFor(QStringLiteral("webp")), QStringLiteral("webp"));
        // Unsupported formats fall back to png (the encoder only does jpg/webp/png).
        QCOMPARE(FilenameTemplate::extensionFor(QStringLiteral("bmp")), QStringLiteral("png"));
        QCOMPARE(FilenameTemplate::extensionFor(QString()), QStringLiteral("png"));
    }
};

QTEST_APPLESS_MAIN(FilenameTemplateTest)
#include "FilenameTemplateTest.moc"
