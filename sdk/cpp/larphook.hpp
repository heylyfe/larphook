// Small C++ helper for the LarpHook C ABI. Header only, no exceptions.
#ifndef LARPHOOK_HPP
#define LARPHOOK_HPP

#include "larphook.h"

#include <string>

namespace larphook {

class Api {
public:
    enum class Status { Ready, NotFound, Incompatible };

    /// Resolve the host API. Returns NotFound when LarpHook.dll is not yet
    /// loaded; call again from a short retry loop.
    static Api try_get() {
        Api result;
        HMODULE host = GetModuleHandleW(L"LarpHook.dll");
        if (host == nullptr) {
            result.status_ = Status::NotFound;
            return result;
        }
        auto getter = reinterpret_cast<LarpHookGetApiFn>(
            reinterpret_cast<void*>(GetProcAddress(host, "LarpHook_GetAPI")));
        if (getter == nullptr) {
            result.status_ = Status::NotFound;
            return result;
        }
        const LarpHookAPI* api = getter();
        if (api == nullptr || api->abi_version != LARPHOOK_API_VERSION ||
            api->struct_size < sizeof(LarpHookAPI) || api->log == nullptr) {
            result.status_ = Status::Incompatible;
            return result;
        }
        result.api_ = api;
        result.status_ = Status::Ready;
        return result;
    }

    Status status() const { return status_; }
    bool ready() const { return status_ == Status::Ready; }

    void log(uint32_t level, const std::string& message) const {
        if (api_ != nullptr && api_->log != nullptr) {
            api_->log(level, message.c_str());
        }
    }

    bool has_capability(const std::string& name) const {
        return api_ != nullptr && api_->has_capability != nullptr &&
               api_->has_capability(name.c_str()) == 1;
    }

    std::string version() const {
        if (api_ == nullptr || api_->version == nullptr) {
            return {};
        }
        const char* text = api_->version();
        return text == nullptr ? std::string{} : std::string(text);
    }

private:
    const LarpHookAPI* api_ = nullptr;
    Status status_ = Status::NotFound;
};

}  // namespace larphook

#endif  // LARPHOOK_HPP
