// SPDX-License-Identifier: AGPL-3.0-or-later
//
// RFC 0023 step 3: item types installed by packages. A library package declaring a pattern type
// installs it with its items, which are listed, picked (queried by type) and packed (an export
// carries the type); uninstalling the package leaves the user's own items of the type listed
// read-only, until none is left and the type is forgotten. A package may declare only types
// under its own ID and never takes another's folder. A type stored in place indexes the files
// of the folders the user chose, where they are, never moving or removing them.
#include "oscairn/session.h"
#include "oscairn/package.h"
#include "oscairn/assets.h"
#include "library_package4.h"
#include "../../plugin-host/src/StateFiles.h"
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#ifndef _WIN32
#include <csignal>
#include <sys/stat.h>
#include <unistd.h>
#endif
#include <functional>
#include <iomanip>
#include <sstream>

using namespace oscairn;
namespace fs = std::filesystem;

namespace
{
    int failures = 0;
    void check(bool ok, const std::string& what) { if(!ok) { std::fprintf(stderr, "FAIL: %s\n", what.c_str()); ++failures; } }
    void write(const fs::path& f, const std::string& text) { fs::create_directories(f.parent_path()); std::ofstream(f, std::ios::binary | std::ios::trunc) << text; }
    std::string quote(const std::string& s) { std::ostringstream out; out << std::quoted(s); return out.str(); }
    void device(const fs::path& home) { fs::create_directories(home); ::setenv("OSCAIRN_DATA_HOME", home.c_str(), 1); }
    std::vector<Control::LibraryItem> ofType(Session& s, const std::string& type) { Control::LibraryQuery q; q.types = {type}; return s.libraryQuery(q).items; }
    std::optional<Control::LibraryType> known(Session& s, const std::string& id)
    {
        for(const auto& t : s.libraryTypes()) if(t.id == id) return t;
        return std::nullopt;
    }
    bool refused(const std::function<void()>& f) { try { f(); return false; } catch(const std::exception&) { return true; } }
    const std::string patternType = R"({"format":"oscairn.type","version":1,"id":"com.example.grooves.pattern","name":"Pattern","plural":"Patterns",
        "recognize":{"folder":".ogroove","document":"groove.json","format":"com.example.grooves.pattern","version":1},"storage":"managed","folder":"Items/com.example.grooves.pattern","identity":"id"})";
    std::string groove(const std::string& id, const std::string& name)
    {
        return R"({"format":"com.example.grooves.pattern","version":1,"info":{"id":")" + id + R"(","name":")" + name +
               R"(","description":"","tags":[],"color":"","revision":"r1","parent":"","hash":"","origin":null},"steps":16})" "\n";
    }
    std::string model(const std::string& id, const std::string& name, uint32_t version, const std::string& payload)
    {
        return "{\"format\":\"com.example.models.model\",\"version\":" + std::to_string(version) +
               ",\"info\":{\"id\":\"" + id + "\",\"name\":\"" + name + "\",\"description\":\"\",\"tags\":[],\"color\":\"\",\"revision\":\"r\",\"parent\":\"\",\"hash\":\"claimed\",\"origin\":null},\"payload\":\"" + payload + "\"}\n";
    }
    // A library package of `id` holding `files` (path -> text) and listing `items`.
    void pack(const fs::path& archive, const std::string& id, const std::vector<std::pair<std::string, std::string>>& files, const std::vector<Package::Item>& items, const std::string& partId = {})
    {
        state_files::TemporaryDirectory stage;
        for(const auto& [path, text] : files) write(stage.path / path, text);
        Package p; p.id = id; p.name = id; p.kind = "library"; p.items = items;
        test::writeLibrary4(archive, p, stage.path, nullptr, "1", partId);
    }
}

int main()
{
    try
    {
        state_files::TemporaryDirectory temp;
        const auto grooves = temp.path / "Grooves.olib", exported = temp.path / "Copy.olib";
        pack(grooves, "com.example.grooves",
             {{"Types/com.example.grooves/pattern.json", patternType},
              {"Items/com.example.grooves.pattern/Basic.ogroove/groove.json", groove("1111aaaa2222bbbb", "Basic")}, {"Items/com.example.grooves.pattern/Shuffle.ogroove/groove.json", groove("3333cccc4444dddd", "Shuffle")}},
             {{"com.example.grooves.pattern", "1111aaaa2222bbbb", "Basic", "Items/com.example.grooves.pattern/Basic.ogroove"}, {"com.example.grooves.pattern", "3333cccc4444dddd", "Shuffle", "Items/com.example.grooves.pattern/Shuffle.ogroove"}});
        // Only under its own ID, and never over Oscairn's folders.
        pack(temp.path / "Elsewhere.olib", "com.example.other", {{"Types/com.example.other/pattern.json", patternType}}, {});
        check(refused([&] { readPackage(temp.path / "Elsewhere.olib", {}); }), "a type not under its package's ID is refused");
        std::string sounds = patternType;
        sounds.replace(sounds.find("\"folder\":\"Items/com.example.grooves.pattern\""), 44, "\"folder\":\"Sounds\"");
        pack(temp.path / "Sounds.olib", "com.example.grooves", {{"Types/com.example.grooves/pattern.json", sounds}}, {});
        check(refused([&] { readPackage(temp.path / "Sounds.olib", {}); }), "a type taking Oscairn's own folder is refused");
        check(readPackage(grooves, {}).types.size() == 1, "the package declares its type");
        std::string copyId;
        // Device A: the package installed as a library, its items listed, picked, copied and packed; then uninstalled.
        {
            device(temp.path / "a");
            Session a(48000, 64);
            const auto installed = a.installArchive(grooves.string(), true);
            const auto type = known(a, "com.example.grooves.pattern");
            const auto items = ofType(a, "com.example.grooves.pattern");
            check(installed.added == 2 && type && type->owner == "com.example.grooves" && !type->readOnly && type->kind == "com.example.grooves.pattern",
                  "the type installed with its package, known and owned by it");
            check(items.size() == 2 && items[0].name == "Basic" && items[0].library == "com.example.grooves" && !items[0].readOnly && fs::exists(temp.path / "a/Types/com.example.grooves/com.example.grooves.pattern.json"),
                  "its items are listed, and the type kept in the data folder");
            const auto listed = a.assetItems("com.example.grooves.pattern", 0);
            check(listed.items.size() == 2 && !listed.truncated && listed.items[0].version == 1 && listed.items[1].version == 1 &&
                  listed.items[0].hash == managedContentHash(listed.items[0].path) && listed.items[1].hash == managedContentHash(listed.items[1].path),
                  "assets.items keeps each managed item's version and computed content hash");
            // Another package's type in the same folder: the first keeps it.
            std::string clash = patternType;
            clash.replace(clash.find("com.example.grooves.pattern\",\"name\""), 27, "com.example.drums.pattern");
            pack(temp.path / "Clash.olib", "com.example.drums", {{"Types/com.example.drums/pattern.json", clash}}, {});
            bool second = false; try { a.installArchive((temp.path / "Clash.olib").string(), true); } catch(const std::exception& e) { second = std::string(e.what()).find("Grooves") != std::string::npos || std::string(e.what()).find("folder") != std::string::npos; }
            check(second && !known(a, "com.example.drums.pattern"), "a second package's type in its folder is refused, and says so");
            copyId = a.libraryCopy(items[0].id);
            Control::PerformanceInfo edit; edit.name = "Basic mine";
            a.libraryEdit(copyId, edit);
            Control::LibraryQuery mine; mine.id = copyId;
            const auto copy = a.libraryQuery(mine).items;
            check(copy.size() == 1 && copy[0].name == "Basic mine" && fs::path(copy[0].path).parent_path() == temp.path / "a/Items/com.example.grooves.pattern", "the user's own copy in the type's folder, editable");
            check(a.exportLibraryItem(copyId, exported.string()).empty(), "an item of the type exported");
            const auto packed = readPackage(exported, {});
            check(packed.types.size() == 1 && packed.types[0].id == "com.example.grooves.pattern" && packed.types[0].owner == "com.example.grooves" &&
                  packed.files.count("Types/com.example.grooves/com.example.grooves.pattern.json"), "the export carries the type, owned by its package");
            a.uninstallLibrary("com.example.grooves");
            const auto left = ofType(a, "com.example.grooves.pattern");
            const auto after = known(a, "com.example.grooves.pattern");
            check(left.size() == 1 && left[0].id == copyId && left[0].readOnly && after && after->readOnly, "uninstalled, the user's own item stays, listed read-only");
            check(refused([&] { a.libraryEdit(copyId, edit); }) && refused([&] { a.libraryCopy(copyId); }), "and is not edited or copied");
            a.deleteLibraryItem(copyId);
            check(!known(a, "com.example.grooves.pattern") && !fs::exists(temp.path / "a/Types/com.example.grooves/com.example.grooves.pattern.json"), "with none left, the type is forgotten");
        }
        // Device B: the export installed: the type comes with it, read-only without its package.
        {
            device(temp.path / "b");
            Session b(48000, 64);
            const auto installed = b.installArchive(exported.string(), false);
            const auto items = ofType(b, "com.example.grooves.pattern");
            const auto type = known(b, "com.example.grooves.pattern");
            check(installed.added == 1 && items.size() == 1 && items[0].name == "Basic mine" && items[0].readOnly && type && type->readOnly,
                  "an item exported with its type installs, read-only until its package is here");
            b.installArchive(grooves.string(), true);
            check(!known(b, "com.example.grooves.pattern")->readOnly && !ofType(b, "com.example.grooves.pattern").front().readOnly, "with the package installed, it is no longer read-only");
        }
        // assets.items over a managed type whose manifest leaves recognize.version out: no items,
        // one, duplicate IDs with other hashes, version filtering and the 1024-item cap.
        {
            device(temp.path / "assets");
            write(temp.path / "assets/Libraries/com.example.models/library.json", R"({"id":"com.example.models","name":"Models"})");
            write(temp.path / "assets/Types/com.example.models/model.json", R"({"format":"oscairn.type","version":1,"id":"com.example.models.model","name":"Model","plural":"Models","recognize":{"folder":".omodel","document":"model.json","format":"com.example.models.model"},"storage":"managed","folder":"Items/com.example.models.model","identity":"id"})");
            Session s(48000, 64);
            check(s.assetItems("com.example.models.model", 0).items.empty(), "assets.items starts empty for a known type");
            write(temp.path / "assets/Items/com.example.models.model/One.omodel/model.json", model("same-id", "Alpha", 1, "one"));
            s.libraryRescan();
            const auto one = s.assetItems("com.example.models.model", 0);
            check(one.items.size() == 1, "assets.items lists one item");
            const auto before_aux = one.items[0].hash;
            write(temp.path / "assets/Items/com.example.models.model/One.omodel/payload.txt", "auxiliary");
            s.libraryRescan();
            const auto refreshed = s.assetItems("com.example.models.model", 0);
            check(refreshed.items.size() == 1 && refreshed.items[0].hash != before_aux &&
                  refreshed.items[0].hash == managedContentHash(refreshed.items[0].path),
                  "assets.items refreshes a managed hash when only an auxiliary file changes");
            write(temp.path / "assets/Items/com.example.models.model/Two.omodel/model.json", model("same-id", "Beta", 2, "two"));
            s.libraryRescan();
            const auto two = s.assetItems("com.example.models.model", 0);
            check(two.items.size() == 2 && two.items[0].id == two.items[1].id && two.items[0].hash != two.items[1].hash &&
                  ((two.items[0].version == 1 && two.items[1].version == 2) || (two.items[0].version == 2 && two.items[1].version == 1)),
                  "assets.items keeps duplicate IDs with different versions and hashes");
            check(s.assetItems("com.example.models.model", 1).items.size() == 1, "maxVersion filters documents above it");
            // An indented document, as packages publish them, is listed too; its hash is its own text's without the info object.
            write(temp.path / "assets/Items/com.example.models.model/Indented.omodel/model.json", "{\n  \"format\": \"com.example.models.model\",\n  \"version\": 1,\n  \"info\": {\n    \"id\": \"indented\",\n    \"name\": \"Indented\",\n    \"description\": \"\",\n    \"tags\": [],\n    \"color\": \"\",\n    \"revision\": \"\",\n    \"parent\": \"\",\n    \"hash\": \"\",\n    \"origin\": null\n  },\n  \"payload\": \"x\"\n}\n");
            s.libraryRescan();
            const auto indented = s.assetItems("com.example.models.model", 0).items;
            check(std::any_of(indented.begin(), indented.end(), [](const auto& i) { return i.id == "indented" && i.hash == "c59a67521b98ff7454c8e63cef11d7e748286b904636b1c280e1bcf41eb51aa4"; }), "an indented model document is listed with its hash");
            fs::remove_all(temp.path / "assets/Items/com.example.models.model/Indented.omodel");
#ifndef _WIN32
            // RFC 0052 hashes the item-folder path, not a symlink's target.
            const auto linkedDocument = model("link-id", "Link", 1, "same");
            write(temp.path / "assets/Items/com.example.models.model/Link.omodel/model.json", linkedDocument);
            write(temp.path / "assets/Items/com.example.models.model/Regular.omodel/model.json", linkedDocument);
            write(temp.path / "assets/target.txt", "auxiliary");
            fs::create_symlink(temp.path / "assets/target.txt", temp.path / "assets/Items/com.example.models.model/Link.omodel/payload.txt");
            write(temp.path / "assets/Items/com.example.models.model/Regular.omodel/payload.txt", "auxiliary");
            s.libraryRescan();
            const auto linked = s.assetItems("com.example.models.model", 0);
            std::string linkHash, regularHash;
            for(const auto& item : linked.items)
            {
                if(item.path.find("Link.omodel") != std::string::npos) linkHash = item.hash;
                if(item.path.find("Regular.omodel") != std::string::npos) regularHash = item.hash;
            }
            check(!linkHash.empty() && !regularHash.empty() && linkHash == regularHash,
                  "assets.items hashes a symlink by its lexical item-folder path");
#endif

            for(int i = 0; i < 1025; ++i)
            {
                const auto name = "Cap" + std::to_string(i);
                write(temp.path / "assets/Items/com.example.models.model" / (name + ".omodel/model.json"), model(name, name, 1, name));
            }
            s.libraryRescan();
            const auto capped = s.assetItems("com.example.models.model", 0);
            check(capped.items.size() == 1024 && capped.truncated, "assets.items returns the first 1024 and reports truncation");
            bool unknown = false;
            try { (void)s.assetItems("no.such.type", 0); } catch(const std::invalid_argument&) { unknown = true; }
            check(unknown, "an unknown type is invalid");
        }
        // RFC 0052's every-file hash also applies to Oscairn's own managed types.
        {
            device(temp.path / "builtin-hash");
            write(temp.path / "builtin-hash/Performances/One.oscairn/performance.json",
                  R"({"format":"oscairn.performance","version":14,"info":{"id":"builtin-one","name":"One","description":"","tags":[],"color":"","revision":"r","parent":"","hash":"claimed","origin":null},"dependencies":{"items":[]},"nodes":[]})");
            write(temp.path / "builtin-hash/Performances/One.oscairn/payload.txt", "auxiliary");
            Session s(48000, 64);
            const auto items = s.assetItems("oscairn.performance", 0);
            check(items.items.size() == 1 && items.items[0].hash == managedContentHash(items.items[0].path),
                  "assets.items uses the every-file hash for an Oscairn managed type");
        }

        // A required .init library part holding only Types/ installs and makes its type known, with no items.
        {
            const auto home = temp.path / "types-only";
            device(home);
            const std::string oldId = "com.example.grooves.pattern", newId = "com.example.typesonly.pattern", initId = "com.example.typesonly.init";
            std::string manifest = patternType;
            for(size_t at = 0; (at = manifest.find(oldId, at)) != std::string::npos; at += newId.size()) manifest.replace(at, oldId.size(), newId);
            pack(temp.path / "TypesOnly.olib", "com.example.typesonly", {{"Types/com.example.typesonly/pattern.json", manifest}}, {}, initId);
            Session s(48000, 64);
            s.installArchive((temp.path / "TypesOnly.olib").string(), true);
            const auto type = known(s, newId);
            const auto items = s.assetItems(newId, 0);
            const auto libraries = s.libraries();
            const bool initInstalled = std::any_of(libraries.begin(), libraries.end(), [&](const auto& l) { return l.id == initId; });
            check(initInstalled && type && !type->readOnly && items.items.empty() && !items.truncated, "a Types-only .init library part installs and its type is known");
            s.uninstallLibrary(initId);
            check(!known(s, newId) && !fs::exists(home / "Types/com.example.typesonly/com.example.typesonly.pattern.json"), "uninstalling .init forgets the orphan type and manifest");
        }
        // Format 4 installs the required init library as <package>.init, even with a minimal
        // library.json. Any dotted part keeps its owner's types until the last part goes.
        {
            const std::string owner = "org.example.organ", typeId = "org.example.organ.voicing", otherTypeId = "org.example.organ.registration";
            const std::string voicing = R"({"format":"oscairn.type","version":1,"id":"org.example.organ.voicing","name":"Voicing","plural":"Voicings","recognize":{"folder":".ovoicing","document":"voicing.json","format":"org.example.organ.voicing"},"storage":"managed","folder":"Items/org.example.organ.voicing","identity":"id"})";
            const std::string registration = R"({"format":"oscairn.type","version":1,"id":"org.example.organ.registration","name":"Registration","plural":"Registrations","recognize":{"folder":".oregistration","document":"registration.json","format":"org.example.organ.registration"},"storage":"managed","folder":"Items/org.example.organ.registration","identity":"id"})";
            const auto home = temp.path / "format4-orphans";
            const auto voicingManifest = home / "Types" / owner / (typeId + ".json");
            const auto registrationManifest = home / "Types" / owner / (otherTypeId + ".json");
            auto seed = [&](const std::string& library, const std::string& id, const std::string& manifest) {
                write(home / "Libraries" / library / "library.json", "{\"id\":\"" + library + "\",\"name\":\"Example\"}");
                write(home / "Types" / owner / (id + ".json"), manifest);
            };
            auto owns = [&](Library& library, const std::string& id) {
                const auto type = itemType(id);
                return type && library.installedOwns(*type);
            };
            removeItemType(typeId);
            removeItemType(otherTypeId);
            seed("org.example.organ.init", typeId, voicing);
            {
                Library library(home);
                library.forgetOrphans();
                check(fs::exists(voicingManifest) && itemType(typeId) && owns(library, typeId), "a minimal Format 4 init library keeps and unlocks its type");
            }
            fs::remove_all(home / "Libraries/org.example.organ.init");
            {
                Library library(home);
                library.forgetOrphans();
                check(!fs::exists(voicingManifest) && !itemType(typeId), "with the init part gone and no items, the orphan type is forgotten");
            }

            seed("org.example.organ.init", typeId, voicing);
            seed("org.example.organ.examples", otherTypeId, registration);
            {
                Library library(home);
                check(itemType(typeId) && itemType(otherTypeId) && owns(library, typeId) && owns(library, otherTypeId), "dotted parts register and unlock their owner's types");
                fs::remove_all(home / "Libraries/org.example.organ.examples");
                library.rescan();
                library.forgetOrphans();
                check(fs::exists(voicingManifest) && fs::exists(registrationManifest) && itemType(typeId) && itemType(otherTypeId), "one dotted part damaged another part's type");
                fs::remove_all(home / "Libraries/org.example.organ.init");
                library.rescan();
                library.forgetOrphans();
                check(!fs::exists(voicingManifest) && !fs::exists(registrationManifest) && !itemType(typeId) && !itemType(otherTypeId), "the last dotted part's orphan types remain");
            }

            // A non-init dotted part needs a safe Types/ declaration; a dependent package with
            // the same prefix but no such declaration is not the owner's library part.
            fs::remove_all(home / "Libraries");
            fs::remove_all(home / "Types");
            write(voicingManifest, voicing);
            write(home / "Libraries/org.example.organ.examples/library.json", "{\"id\":\"org.example.organ.examples\",\"name\":\"Examples\",\"files\":{\"Types/org.example.organ/voicing.json\":\"" + assets::sha256(voicing) + "\"}}");
            {
                Library library(home);
                check(fs::exists(voicingManifest) && itemType(typeId) && owns(library, typeId), "a safe non-init declaration did not retain the type");
            }
            fs::remove_all(home / "Libraries/org.example.organ.examples");
            {
                Library library(home);
                check(!fs::exists(voicingManifest) && !itemType(typeId), "the declared part's removal left an orphan");
            }
            write(voicingManifest, voicing);
            write(home / "Libraries/org.example.organ.hammond/library.json", "{\"id\":\"org.example.organ.hammond\",\"name\":\"Models\",\"files\":{\"Items/org.example.organ.voicing/One.ovoicing/voicing.json\":\"hash\"}}");
            {
                Library library(home);
                check(!fs::exists(voicingManifest) && !itemType(typeId), "a same-prefix dependent package without a Types declaration kept the type");
            }
            removeItemType(typeId);

            // Declarations are per type, not per owner: one part cannot keep its sibling alive.
            fs::remove_all(home / "Libraries");
            fs::remove_all(home / "Types");
            removeItemType(typeId);
            removeItemType(otherTypeId);
            write(voicingManifest, voicing);
            write(registrationManifest, registration);
            write(home / "Libraries/org.example.organ.examples/library.json", "{\"id\":\"org.example.organ.examples\",\"name\":\"Examples\",\"files\":{\"Types/org.example.organ/voicing.json\":\"" + assets::sha256(voicing) + "\"}}");
            {
                Library library(home);
                check(itemType(typeId) && owns(library, typeId) && !itemType(otherTypeId) && !fs::exists(registrationManifest), "one declaration kept another type alive");
            }
            removeItemType(typeId);
            removeItemType(otherTypeId);

            fs::remove_all(home / "Libraries");
            fs::remove_all(home / "Types");
            seed("org.example.organ-extra", typeId, voicing);
            {
                Library library(home);
                check(!fs::exists(voicingManifest) && !itemType(typeId), "a library ID sharing only a prefix without a dot keeps the type alive");
            }

            fs::remove_all(home / "Libraries");
            fs::remove_all(home / "Types");
            fs::remove_all(home / "Items/org.example.organ.voicing");
            seed("org.example.organ.init", typeId, voicing);
            write(home / "Items/org.example.organ.voicing/One.ovoicing/voicing.json", R"({"format":"org.example.organ.voicing","version":1,"info":{"id":"one","name":"One","description":"","tags":[],"color":"","revision":"r","parent":"","hash":"","origin":null}})");
            {
                Library library(home);
                auto one = [&]() -> const Control::LibraryItem* {
                    for(const auto& item : library.items()) if(item.id == "one") return &item;
                    return nullptr;
                };
                check(one() && !one()->readOnly, "the init part's item is read-only");
                fs::remove_all(home / "Libraries/org.example.organ.init");
                library.rescan();
                check(one() && one()->readOnly && itemType(typeId), "the orphan item is editable or its type was forgotten too early");
                fs::remove_all(home / "Items/org.example.organ.voicing/One.ovoicing");
                library.rescan();
                library.forgetOrphans();
                check(!itemType(typeId), "the type remains after its last item and part are gone");
            }

            // Hostile metadata, duplicate manifests and oversized files do not create ownership.
            fs::remove_all(home / "Libraries");
            fs::remove_all(home / "Types");
            write(voicingManifest, voicing);
            write(home / "Types" / owner / "duplicate.json", voicing);
            write(home / "Types" / owner / "oversized.json", std::string(64 * 1024 + 1, 'x'));
            const std::string digest = assets::sha256(voicing);
            std::string files;
            auto add = [&](const std::string& path) {
                if(!files.empty()) files += ',';
                files += quote(path) + ":" + quote(digest);
            };
            files += quote("Types/" + owner + "/voicing.json") + ":" + quote(std::string(64, '0'));
            // A safe key with a wrong digest and unsafe keys with the right one must not create an owner.
            add("Types/" + owner + "/../escape.json");
            add("Types/" + owner + "/.voicing.json");
            add("Types/" + owner + "/foo\\bar.json");
            add("Types/" + owner + "/C:.json");
            write(home / "Libraries/org.example.organ.examples/library.json", "{\"id\":\"org.example.organ.examples\",\"name\":\"Example\",\"files\":{" + files + "}}");
            {
                Library library(home);
                check(!fs::exists(voicingManifest) && !itemType(typeId), "hostile metadata or a duplicate kept an orphan alive");
            }

            // A valid manifest beyond the 64 KiB limit is not accepted.
            fs::remove_all(home / "Libraries");
            fs::remove_all(home / "Types");
            removeItemType(typeId);
            write(home / "Libraries/org.example.organ.init/library.json", "{\"id\":\"org.example.organ.init\",\"name\":\"Example\"}");
            write(voicingManifest, voicing + std::string(64 * 1024, ' '));
            {
                Library library(home);
                check(!itemType(typeId), "an oversized manifest was accepted");
            }
            removeItemType(typeId);

#ifndef _WIN32
            // A FIFO is rejected before open; the watchdog bounds a regression to a failure.
            fs::remove_all(home / "Libraries");
            fs::remove_all(home / "Types");
            removeItemType(typeId);
            write(home / "Libraries/org.example.organ.init/library.json", "{\"id\":\"org.example.organ.init\",\"name\":\"Example\"}");
            const auto fifo = home / "Types" / owner / "fifo.json";
            fs::create_directories(fifo.parent_path());
            ::mkfifo(fifo.c_str(), 0600);
            ::alarm(5);
            {
                Library library(home);
                ::alarm(0);
                check(!itemType(typeId), "a FIFO was opened as a type manifest");
            }
            ::alarm(0);
            removeItemType(typeId);
            // A link under Types/ cannot supply an external manifest.
            fs::remove_all(home / "Libraries");
            fs::remove_all(home / "Types");
            write(home / "external.json", voicing);
            fs::create_directories(voicingManifest.parent_path());
            fs::create_symlink(home / "external.json", voicingManifest);
            write(home / "Libraries/org.example.organ.init/library.json", "{\"id\":\"org.example.organ.init\",\"name\":\"Example\"}");
            {
                Library library(home);
                check(!itemType(typeId), "a symlink supplied an external type manifest");
            }
            // Nor can a linked library folder, owner folder or Types folder.
            const auto external = home / "external";
            auto linked = [&](const fs::path& link, const fs::path& target, const char* what) {
                fs::remove_all(home / "Libraries");
                fs::remove_all(home / "Types");
                fs::remove_all(external);
                removeItemType(typeId);
                write(home / "Libraries/org.example.organ.init/library.json", "{\"id\":\"org.example.organ.init\",\"name\":\"Example\"}");
                write(voicingManifest, voicing);
                fs::create_directories(target.parent_path());
                fs::rename(link, target);
                fs::create_symlink(target, link);
                Library library(home);
                check(!itemType(typeId) || !library.installedOwns(*itemType(typeId)), what);
            };
            linked(home / "Libraries/org.example.organ.init", external / "org.example.organ.init", "a linked library folder kept the type");
            linked(home / "Types" / owner, external / owner, "a linked owner folder supplied a type manifest");
            linked(home / "Types", external / "Types", "a linked Types folder supplied a type manifest");
            fs::remove_all(external);
#endif

            // A type ID past the 64-byte package ID limit (item type IDs go to 128) is declared as any other.
            {
                fs::remove_all(home / "Libraries");
                fs::remove_all(home / "Types");
                removeItemType(typeId);
                const std::string longId = owner + "." + std::string(70, 'v');
                std::string manifest = voicing;
                for(size_t at = 0; (at = manifest.find(typeId, at)) != std::string::npos; at += longId.size()) manifest.replace(at, typeId.size(), longId);
                const auto longManifest = home / "Types" / owner / (longId + ".json");
                write(longManifest, manifest);
                write(home / "Libraries/org.example.organ.examples/library.json", "{\"id\":\"org.example.organ.examples\",\"name\":\"Examples\",\"files\":{\"Types/org.example.organ/voicing.json\":\"" + assets::sha256(manifest) + "\"}}");
                {
                    Library library(home);
                    check(fs::exists(longManifest) && itemType(longId) && owns(library, longId), "a declared type ID longer than 64 bytes was not retained");
                }
                removeItemType(longId);
            }

            // Session::libraryTypes uses the same ownership rule before and after removal.
            fs::remove_all(home / "Libraries");
            fs::remove_all(home / "Types");
            removeItemType(typeId);
            seed("org.example.organ.init", typeId, voicing);
            device(home);
            {
                Session session(48000, 64);
                const auto active = known(session, typeId);
                check(active && !active->readOnly, "libraryTypes does not unlock the init part's type");
                fs::remove_all(home / "Libraries/org.example.organ.init");
                session.libraryRescan();
                const auto orphan = known(session, typeId);
                check(orphan && orphan->readOnly, "libraryTypes does not lock the orphan type");
            }
            fs::remove_all(home);
            removeItemType(typeId);
            removeItemType(otherTypeId);
        }

        // Device C: a type stored in place indexes the folders chosen, where they are.
        {
            device(temp.path / "c");
            pack(temp.path / "Tracks.olib", "com.example.tracks",
                 {{"Types/com.example.tracks/track.json", R"({"format":"oscairn.type","version":1,"id":"com.example.tracks.track","name":"Track","plural":"Tracks","recognize":{"extensions":[".wav"]},"storage":"in-place","folder":"Items/com.example.tracks.track","identity":"path"})"}}, {});
            Session c(48000, 64);
            c.installArchive((temp.path / "Tracks.olib").string(), true);
            const auto music = temp.path / "music";
            write(music / "Intro.wav", "a"); write(music / "Loud.WAV", "b"); write(music / "notes.txt", "c"); write(music / ".hidden.wav", "d"); write(music / "set/Outro.wav", "e");
            check(refused([&] { c.addLibraryFolder((temp.path / "nothing").string()); }), "a folder that is not there is refused");
            c.addLibraryFolder(music.string());
            auto tracks = ofType(c, "com.example.tracks.track");
            std::vector<std::string> names;
            for(const auto& t : tracks) names.push_back(t.name);
            check(names == std::vector<std::string>{"Intro", "Loud", "Outro"} && tracks[0].inPlace && tracks[0].readOnly && c.libraryFolders().size() == 1,
                  "its files listed where they are, by name, the rest left out");
            check(refused([&] { c.deleteLibraryItem(tracks[0].id); }) && fs::exists(music / "Intro.wav"), "an item in place is never removed");
            check(refused([&] { c.exportLibraryItem(tracks[0].id, (temp.path / "Track.olib").string()); }), "nor packed");
            c.libraryRescan();
            check(ofType(c, "com.example.tracks.track").size() == 3 && ofType(c, "com.example.tracks.track")[0].id == tracks[0].id, "a rescan keeps each by its identity");
            c.removeLibraryFolder(c.libraryFolders().front());
            check(ofType(c, "com.example.tracks.track").empty() && fs::exists(music / "Intro.wav"), "the folder taken out, its files are no longer listed, and stay");
        }
    }
    catch(const std::exception& e) { std::fprintf(stderr, "FAIL: %s\n", e.what()); ++failures; }
    if(!failures) std::puts("ok: item types installed by packages: listed, picked, packed, read-only once their package goes, and stored in place");
    return failures ? 1 : 0;
}
