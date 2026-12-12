#include "StoreStartup.h"

#include <roapi.h>
#include <winrt/Windows.ApplicationModel.h>
#include <winrt/Windows.Foundation.h>

namespace {
namespace wam = winrt::Windows::ApplicationModel;

// Must match TaskId in packaging/windows/AppxManifest.xml.in.
constexpr wchar_t kTaskId[] = L"UnisicStartup";

// The pool thread joins the multithreaded apartment for the call, as
// WindowsOcr_win.cpp does: .get() must not block a single-threaded one.
struct Apartment {
    HRESULT hr = RoInitialize(RO_INIT_MULTITHREADED);
    Apartment() = default;
    Apartment(const Apartment &) = delete;
    Apartment &operator=(const Apartment &) = delete;
    ~Apartment()
    {
        if (SUCCEEDED(hr))
            RoUninitialize();
    }
};
} // namespace

int StoreStartup::apply(int want)
{
    const Apartment apartment;
    if (FAILED(apartment.hr))
        return Error;
    try {
        const wam::StartupTask task = wam::StartupTask::GetAsync(kTaskId).get();
        if (want == 1)
            return int(task.RequestEnableAsync().get());
        if (want == 0)
            task.Disable();
        return int(task.State());
    } catch (const winrt::hresult_error &) {
        // Not packaged, or the manifest lacks the task: report it, never throw
        // across the Qt worker.
        return Error;
    }
}
