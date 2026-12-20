// SPDX-License-Identifier: AGPL-3.0-or-later
// #23 stage 9's oracle: the C++ hardware service (core/hardware/src/service.cpp) and capabilities
// reader (capabilities.cpp), driven through one fixed script. It prints every result, lease, status,
// failure, JSON document and output byte (hex), and the Rust test (service.rs) drives the same script
// through the Rust port and compares the transcript byte for byte.
#include "simulated.h"
#include <oscairn/hardware.h>
#include <cstdio>
#include <cstring>
#include <fstream>
#include <sstream>
#include <string>
#include <vector>

namespace kick::clap {
void Host::setHardware(HardwareAccess*) noexcept {}
}

using namespace oscairn::hardware;

namespace {
void field(const char* tag, const std::string& s) {
    std::printf("%s %zu:", tag, s.size());
    std::fwrite(s.data(), 1, s.size(), stdout);
}
void status(const char* tag, int32_t s) { std::printf("status %s %d\n", tag, s); }
void lease(const char* tag, const oscairn_hardware_lease_t& l) {
    std::printf("lease %s id=%u pipeline=%u fallback=%d\n", tag, l.id, l.pipeline_frames, l.cpu_fallback ? 1 : 0);
}
void hex(const char* tag, const unsigned char* p, size_t n) {
    std::printf("hex %s ", tag);
    for (size_t i = 0; i < n; ++i) std::printf("%02x", p[i]);
    std::printf("\n");
}
void info(const char* tag, bool ok, const oscairn_hardware_accelerator_t& a) {
    std::printf("info %s ok=%d", tag, ok ? 1 : 0);
    if (!ok) { std::printf("\n"); return; }
    std::printf("\n");
    hex("id", reinterpret_cast<const unsigned char*>(a.id), sizeof a.id);
    hex("kind", reinterpret_cast<const unsigned char*>(a.kind), sizeof a.kind);
    hex("abi", reinterpret_cast<const unsigned char*>(a.abi), sizeof a.abi);
    hex("firmware", reinterpret_cast<const unsigned char*>(a.firmware), sizeof a.firmware);
    hex("firmware_version", reinterpret_cast<const unsigned char*>(a.firmware_version), sizeof a.firmware_version);
    std::printf("capacity voices=%u parts=%u memory=%llu pipeline=%u offline=%d available=%d\n",
                a.voices, a.parts, static_cast<unsigned long long>(a.memory_bytes), a.pipeline_frames,
                a.offline ? 1 : 0, a.available ? 1 : 0);
}
void failure(const char* tag, const Service::Failure& f) {
    std::printf("failure %s accelerator=", tag);
    field("", f.accelerator);
    std::printf(" lease=%u time=%lld fallback=%d\n", f.lease, static_cast<long long>(f.time), f.cpuFallback ? 1 : 0);
}
void failures(const char* tag, const std::vector<Service::Failure>& v) {
    std::printf("failures %s count=%zu\n", tag, v.size());
    for (size_t i = 0; i < v.size(); ++i) failure(std::to_string(i).c_str(), v[i]);
}
void json(const char* tag, const std::string& s) {
    std::printf("json %s ", tag);
    field("", s);
    std::printf("\n");
}
void text(const char* tag, const std::string& s) {
    std::printf("text %s ", tag);
    field("", s);
    std::printf("\n");
}
void out(const char* tag, int32_t st, int64_t steady, uint32_t bytes, const unsigned char* data) {
    std::printf("out %s status=%d steady=%lld bytes=%u data=", tag, st, static_cast<long long>(steady), bytes);
    for (uint32_t i = 0; i < bytes; ++i) std::printf("%02x", data[i]);
    std::printf("\n");
}

oscairn_hardware_request_t request(uint32_t voices, uint64_t memory = 0, const char* region = nullptr) {
    oscairn_hardware_request_t r{};
    r.operation = test::sineOperation;
    r.voices = voices;
    r.memory_bytes = memory;
    r.region = region;
    r.max_input_bytes = sizeof(test::SineJob);
    r.max_output_bytes = 512 * sizeof(float);
    return r;
}
std::vector<std::unique_ptr<Driver>> sim(test::SimulatedDriver** out) {
    std::vector<std::unique_ptr<Driver>> d;
    auto s = std::make_unique<test::SimulatedDriver>();
    if (out) *out = s.get();
    d.push_back(std::move(s));
    return d;
}
void result_collect(const char* tag, Service& s, uint32_t owner, uint32_t epoch, uint32_t id,
                    oscairn_hardware_result_t& r, unsigned char* buffer) {
    std::memset(buffer, 0, 512 * sizeof(float));
    r.output = buffer;
    r.output_bytes = 512 * sizeof(float);
    const int32_t st = s.collect(reinterpret_cast<const void*>(static_cast<uintptr_t>(owner)), epoch, id, r);
    out(tag, st, r.steady_time, r.output_bytes, buffer);
}
} // namespace

int main(int argc, char** argv) {
    if (argc != 2) return 2;
    std::ifstream f(argv[1]);
    std::stringstream ss;
    ss << f.rdbuf();
    const std::string profileText = ss.str();
    const auto caps = fromProfile(profileText);

    // CPU-only.
    {
        Service cpu(cpuOnly(), {});
        status("cpu.count", cpu.count());
        oscairn_hardware_accelerator_t a{};
        info("cpu.get0", cpu.get(0, a), a);
        status("cpu.supports0", cpu.supports(0, test::sineOperation) ? 1 : 0);
        oscairn_hardware_lease_t l{};
        status("cpu.reserve", cpu.reserve(&cpu, 0, request(1), l));
        text("cpu.unavailable", cpu.unavailable(0));
        failures("cpu.failures", cpu.failures());
        json("cpu.json", cpu.json());
        status("cpu.current.count", current().count());
        json("cpu.current.json", current().json());
    }
    // Declared, no service in the build.
    {
        Service none(caps, {});
        oscairn_hardware_accelerator_t a{};
        info("none.get0", none.get(0, a), a);
        text("none.unavailable", none.unavailable(0));
        text("none.unavailable1", none.unavailable(1));
        oscairn_hardware_lease_t l{};
        status("none.reserve", none.reserve(&none, 0, request(1), l));
        json("none.json", none.json());
    }
    // Wrong firmware.
    {
        auto other = caps;
        other.accelerators[0].firmware.id = "oscairn.sim.beta";
        test::SimulatedDriver* drv = nullptr;
        Service wrong(other, sim(&drv));
        oscairn_hardware_accelerator_t a{};
        info("wrong.get0", wrong.get(0, a), a);
        text("wrong.unavailable", wrong.unavailable(0));
        json("wrong.json", wrong.json());
    }
    // Discovery and reservations: 8 voices, 2 parts, 64 KiB, exclusive region osc.
    {
        test::SimulatedDriver* drv = nullptr;
        Service s(caps, sim(&drv), 30);
        oscairn_hardware_accelerator_t a{};
        info("s.get0", s.get(0, a), a);
        status("s.get1", s.get(1, a) ? 1 : 0);
        status("s.supports.sine", s.supports(0, test::sineOperation) ? 1 : 0);
        status("s.supports.saw", s.supports(0, "oscairn.sim.saw/1") ? 1 : 0);
        status("s.supports.null", s.supports(0, nullptr) ? 1 : 0);
        status("s.supports.index1", s.supports(1, test::sineOperation) ? 1 : 0);
        const uintptr_t owner1 = 0x1000, owner2 = 0x2000;
        const void* o1 = reinterpret_cast<const void*>(owner1);
        const void* o2 = reinterpret_cast<const void*>(owner2);
        oscairn_hardware_lease_t l1{}, l2{}, l3{}, l4{};
        auto bad = request(1);
        bad.operation = nullptr;
        status("s.reserve.nullop", s.reserve(o1, 0, bad, l1));
        bad = request(1);
        bad.max_input_bytes = (16u << 20) + 1;
        status("s.reserve.biginput", s.reserve(o1, 0, bad, l1));
        bad = request(1);
        bad.max_output_bytes = (16u << 20) + 1;
        status("s.reserve.bigoutput", s.reserve(o1, 0, bad, l1));
        status("s.reserve.index1", s.reserve(o1, 1, request(1), l1));
        status("s.reserve.5", s.reserve(o1, 0, request(5), l1));
        lease("l1", l1);
        status("s.reserve.4", s.reserve(o2, 0, request(4), l2));
        status("s.reserve.3", s.reserve(o2, 0, request(3), l2));
        lease("l2", l2);
        s.release(o2, l1.id); // another owner's release is ignored
        status("s.reserve.region_after_ignored_release", s.reserve(o2, 0, request(0, 0, "osc"), l3));
        lease("l3", l3);
        s.release(o1, l1.id);
        status("s.reserve.4_after_release", s.reserve(o2, 0, request(4), l1));
        lease("l1b", l1);
        s.release(o2, l1.id);
        s.release(o2, l3.id);
        s.release(o2, l2.id);
        status("s.reserve.mem40000", s.reserve(o1, 0, request(0, 40000), l1));
        status("s.reserve.mem30000", s.reserve(o2, 0, request(0, 30000), l3));
        s.release(o1, l1.id);
        status("s.reserve.region1", s.reserve(o1, 0, request(0, 0, "osc"), l1));
        status("s.reserve.region_busy", s.reserve(o2, 0, request(0, 0, "osc"), l3));
        auto bank = request(0); bank.bank = "saw";
        auto region = request(0, 0, "fx");
        auto op = request(0); op.operation = "oscairn.sim.saw/1";
        auto emptybank = request(0); emptybank.bank = "";
        auto emptyregion = request(0, 0, "");
        status("s.reserve.badbank", s.reserve(o2, 0, bank, l3));
        status("s.reserve.badregion", s.reserve(o2, 0, region, l3));
        status("s.reserve.badop", s.reserve(o2, 0, op, l3));
        status("s.reserve.emptybank", s.reserve(o2, 0, emptybank, l3));
        status("s.reserve.emptyregion", s.reserve(o2, 0, emptyregion, l3));
        auto parts = request(0); parts.parts = 3;
        status("s.reserve.parts3", s.reserve(o2, 0, parts, l3));
        auto parts2 = request(0); parts2.parts = 2;
        status("s.reserve.parts2", s.reserve(o2, 0, parts2, l3));
        lease("l3parts", l3);
        s.release(o2, l3.id);
        // Owners, jobs, epochs.
        const test::SineJob job{0.0, 0.1, 0.5f, 0};
        const oscairn_hardware_job_t j{0, 64, &job, sizeof job};
        status("s.submit.other_owner", s.submit(o2, 1, l1.id, j));
        unsigned char buffer[512 * sizeof(float)];
        oscairn_hardware_result_t r{0, buffer, sizeof buffer};
        status("s.collect.nothing", s.collect(o1, 1, l1.id, r));
        status("s.submit.1", s.submit(o1, 1, l1.id, j));
        status("s.submit.busy", s.submit(o1, 1, l1.id, j));
        result_collect("collect.1", s, owner1, 1, l1.id, r, buffer);
        status("s.submit.2", s.submit(o1, 1, l1.id, j));
        result_collect("collect.stale", s, owner1, 2, l1.id, r, buffer);
        status("s.submit.3", s.submit(o1, 1, l1.id, j));
        {
            unsigned char small[16];
            oscairn_hardware_result_t rs{0, small, sizeof small};
            status("s.collect.small", s.collect(o1, 1, l1.id, rs));
            std::printf("small bytes=%u\n", rs.output_bytes);
        }
        status("s.submit.4", s.submit(o1, 1, l1.id, j));
        {
            oscairn_hardware_result_t rn{0, nullptr, sizeof buffer};
            status("s.collect.null", s.collect(o1, 1, l1.id, rn));
            std::printf("null bytes=%u\n", rn.output_bytes);
        }
        const oscairn_hardware_job_t big{0, 64, &job, 4096};
        status("s.submit.biginput", s.submit(o1, 1, l1.id, big));
        const oscairn_hardware_job_t nullbytes{0, 64, nullptr, sizeof job};
        status("s.submit.nullinput", s.submit(o1, 1, l1.id, nullbytes));
        const oscairn_hardware_job_t zeroinput{0, 64, nullptr, 0};
        status("s.submit.zeroinput", s.submit(o1, 1, l1.id, zeroinput));
        result_collect("collect.zeroinput", s, owner1, 1, l1.id, r, buffer);
        const oscairn_hardware_job_t late_time{123, 64, &job, sizeof job};
        status("s.submit.time123", s.submit(o1, 7, l1.id, late_time));
        result_collect("collect.time123", s, owner1, 7, l1.id, r, buffer);
        // Bad lease ids.
        status("s.submit.id0", s.submit(o1, 1, 0, j));
        status("s.submit.id65", s.submit(o1, 1, 65, j));
        status("s.collect.id0", s.collect(o1, 1, 0, r));
        status("s.release.id0", (s.release(o1, 0), 0));
        // CPU fallback accounting: 30 us.
        auto fallback = request(1); fallback.cpu_fallback_us = 20;
        status("s.reserve.fb20", s.reserve(o1, 0, fallback, l2));
        lease("l2fb", l2);
        status("s.reserve.fb20_again", s.reserve(o2, 0, fallback, l4));
        lease("l4fb", l4);
        s.releaseAll(o1);
        s.releaseAll(o2);
        json("s.json.empty", s.json());
        auto fb30 = request(1); fb30.cpu_fallback_us = 30;
        status("s.reserve.fb30", s.reserve(o1, 0, fb30, l2));
        lease("l2fb30", l2);
        s.release(o1, l2.id);
        auto fb31 = request(1); fb31.cpu_fallback_us = 31;
        status("s.reserve.fb31", s.reserve(o1, 0, fb31, l2));
        lease("l2fb31", l2);
        auto fb0 = request(1); fb0.cpu_fallback_us = 0;
        status("s.reserve.fb0", s.reserve(o1, 0, fb0, l2));
        lease("l2fb0", l2);
        s.releaseAll(o1);
        json("s.json.freed", s.json());
        // The maximum transfer size is allowed; one byte more is refused (already checked above).
        {
            auto maxin = request(0);
            maxin.max_input_bytes = 16u << 20;
            maxin.max_output_bytes = 0;
            status("s.reserve.max_transfer", s.reserve(o1, 0, maxin, l2));
            lease("max_transfer", l2);
            s.release(o1, l2.id);
        }
        // Lease slot exhaustion and id generation.
        {
            Service many(caps, sim(nullptr));
            std::vector<oscairn_hardware_lease_t> leases(65);
            for (int i = 0; i < 64; ++i) {
                status("many.reserve", many.reserve(o1, 0, request(0), leases[i]));
                std::printf("many.id %u\n", leases[i].id);
            }
            status("many.65", many.reserve(o1, 0, request(0), leases[64]));
            many.release(o1, leases[0].id);
            status("many.reuse", many.reserve(o1, 0, request(0), leases[0]));
            std::printf("many.reuse.id %u\n", leases[0].id);
            many.releaseAll(o1);
            json("many.json", many.json());
        }
    }
    // A failure: one failure fails every lease on it, and is reported.
    {
        test::SimulatedDriver* drv = nullptr;
        Service s(caps, sim(&drv), 100);
        oscairn_hardware_lease_t l{};
        status("f.reserve", s.reserve(reinterpret_cast<const void*>(uintptr_t(0x3000)), 0, request(1, 0, "osc"), l));
        lease("f.l", l);
        const test::SineJob job{0.0, 0.1, 0.5f, 0};
        drv->failFrom = 100;
        unsigned char buffer[512 * sizeof(float)];
        oscairn_hardware_result_t r{0, buffer, sizeof buffer};
        const oscairn_hardware_job_t j0{0, 64, &job, sizeof job};
        status("f.submit0", s.submit(reinterpret_cast<const void*>(uintptr_t(0x3000)), 1, l.id, j0));
        result_collect("f.collect0", s, 0x3000, 1, l.id, r, buffer);
        const oscairn_hardware_job_t j100{100, 64, &job, sizeof job};
        status("f.submit100", s.submit(reinterpret_cast<const void*>(uintptr_t(0x3000)), 1, l.id, j100));
        result_collect("f.collect100", s, 0x3000, 1, l.id, r, buffer);
        status("f.submit_again", s.submit(reinterpret_cast<const void*>(uintptr_t(0x3000)), 1, l.id, j100));
        text("f.unavailable", s.unavailable(0));
        oscairn_hardware_accelerator_t a{};
        info("f.get0", s.get(0, a), a);
        oscairn_hardware_lease_t l2{};
        status("f.reserve_after_fail", s.reserve(reinterpret_cast<const void*>(uintptr_t(0x3000)), 0, request(0), l2));
        failures("f.failures", s.failures());
        json("f.json", s.json());
        s.release(reinterpret_cast<const void*>(uintptr_t(0x3000)), l.id);
        failures("f.failures_released", s.failures());
        json("f.json_released", s.json());
    }
    // A late job is not a failure.
    {
        test::SimulatedDriver* drv = nullptr;
        Service s(caps, sim(&drv));
        oscairn_hardware_lease_t l{};
        status("late.reserve", s.reserve(reinterpret_cast<const void*>(uintptr_t(0x4000)), 0, request(0), l));
        drv->lateFrom = 50;
        drv->lateUntil = 52;
        const test::SineJob job{0.0, 0.1, 0.5f, 0};
        unsigned char buffer[512 * sizeof(float)];
        oscairn_hardware_result_t r{0, buffer, sizeof buffer};
        const oscairn_hardware_job_t j50{50, 64, &job, sizeof job};
        status("late.submit50", s.submit(reinterpret_cast<const void*>(uintptr_t(0x4000)), 1, l.id, j50));
        result_collect("late.collect50", s, 0x4000, 1, l.id, r, buffer);
        const oscairn_hardware_job_t j52{52, 64, &job, sizeof job};
        status("late.submit52", s.submit(reinterpret_cast<const void*>(uintptr_t(0x4000)), 1, l.id, j52));
        result_collect("late.collect52", s, 0x4000, 1, l.id, r, buffer);
        failures("late.failures", s.failures());
        text("late.unavailable", s.unavailable(0));
        json("late.json", s.json());
    }
    // Unknown capacity is not promised.
    {
        auto unknown = caps;
        unknown.accelerators[0].voices.reset();
        unknown.accelerators[0].parts.reset();
        unknown.accelerators[0].memory.reset();
        Service s(unknown, sim(nullptr));
        oscairn_hardware_accelerator_t a{};
        info("unknown.get0", s.get(0, a), a);
        oscairn_hardware_lease_t l{};
        status("unknown.voices1", s.reserve(&s, 0, request(1), l));
        auto mem = request(0, 1);
        status("unknown.memory1", s.reserve(&s, 0, mem, l));
        auto parts = request(0); parts.parts = 1;
        status("unknown.parts1", s.reserve(&s, 0, parts, l));
        status("unknown.zero", s.reserve(&s, 0, request(0), l));
        lease("unknown.l", l);
        json("unknown.json", s.json());
    }
    // JSON escaping and %.17g formatting across exponent boundaries.
    {
        auto styled = caps;
        styled.accelerators[0].device = "a\"b\\c\nd\x01" "e\x7f";
        styled.clocks[0].rate = 0.1;
        styled.clocks[0].driftPpm = -0.0;
        ClockDomain c2;
        c2.id = "c2"; c2.rate = 1e-4; c2.driftPpm = 1e-5;
        ClockDomain c3;
        c3.id = "c3"; c3.rate = 1e16; c3.driftPpm = 1e17;
        ClockDomain c4;
        c4.id = "c4"; c4.rate = 1e-323; c4.driftPpm = 1234567890123456.0;
        styled.clocks.push_back(c2);
        styled.clocks.push_back(c3);
        styled.clocks.push_back(c4);
        Service s(styled, {});
        json("styled.json", s.json());
    }
    // Process-wide current.
    {
        Service s(caps, sim(nullptr));
        setCurrent(&s);
        std::printf("current.count %u\n", current().count());
        json("current.json", current().json());
        setCurrent(nullptr);
        std::printf("current.restored %u\n", current().count());
    }
    return 0;
}
