#pragma once
#include <QRegularExpression>
#include <QString>
#include <QVersionNumber>

// Release-tag comparison for the update checker. Header-only and free of
// QObject/network so the semantics are unit-testable (VersionCompareTest).
namespace UpdateVersion {

// "v0.5.1b" -> QVersionNumber(0,5,1) with suffix "b". A leading v/V (the
// release-tag convention) is stripped; whatever follows the numeric-dot part
// is the pre-release suffix.
inline QVersionNumber numericPart(const QString &s, QString *suffix = nullptr)
{
    QString t = s.trimmed();
    if (t.startsWith(QLatin1Char('v')) || t.startsWith(QLatin1Char('V')))
        t.remove(0, 1);
    qsizetype idx = 0;
    const QVersionNumber num = QVersionNumber::fromString(t, &idx);
    if (suffix)
        *suffix = num.isNull() ? QString() : t.mid(idx);
    return num;
}

// Two prerelease suffixes of the same version, "-test8" against "-test7" or
// "b2" against "b": a word and a number, in either part optional. alpha <
// beta < rc; any other word ("test", the tester builds) ranks with beta, and
// within one rank the higher number wins (no number counts as 0).
inline bool suffixNewer(const QString &remote, const QString &local)
{
    static const QRegularExpression parts(QStringLiteral("^[-._]?([A-Za-z]*)[-._]?(\\d*)$"));
    const auto rank = [](const QString &word) {
        if (word == QLatin1String("a") || word == QLatin1String("alpha"))
            return 1;
        if (word == QLatin1String("rc"))
            return 3;
        return 2;
    };
    const QRegularExpressionMatch r = parts.match(remote.toLower());
    const QRegularExpressionMatch l = parts.match(local.toLower());
    if (!r.hasMatch() || !l.hasMatch())
        return false;
    if (rank(r.captured(1)) != rank(l.captured(1)))
        return rank(r.captured(1)) > rank(l.captured(1));
    return r.captured(2).toLongLong() > l.captured(2).toLongLong();
}

// True when `remote` (a release tag: the newest full release on the stable
// channel, the newest release of any kind on beta) supersedes the running
// `local` version. Equal numerics: a final release supersedes a prerelease
// ("0.5.1b" upgrades to "0.5.1"), never the reverse, and between two
// prereleases the suffix decides ("0.8.10-test7" upgrades to "-test8").
// An unparsable remote is never an update.
inline bool isNewer(const QString &remote, const QString &local)
{
    QString remoteSuffix, localSuffix;
    const QVersionNumber r = numericPart(remote, &remoteSuffix);
    const QVersionNumber l = numericPart(local, &localSuffix);
    if (r.isNull())
        return false;
    if (r != l)
        return r > l;
    if (localSuffix.isEmpty())
        return false;
    return remoteSuffix.isEmpty() || suffixNewer(remoteSuffix, localSuffix);
}

} // namespace UpdateVersion
