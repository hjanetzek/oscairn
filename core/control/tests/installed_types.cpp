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
#include "library_package4.h"
#include "../../plugin-host/src/StateFiles.h"
#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <functional>

using namespace oscairn;
namespace fs = std::filesystem;

namespace
{
    int failures = 0;
    void check(bool ok, const std::string& what) { if(!ok) { std::fprintf(stderr, "FAIL: %s\n", what.c_str()); ++failures; } }
    void write(const fs::path& f, const std::string& text) { fs::create_directories(f.parent_path()); std::ofstream(f, std::ios::binary | std::ios::trunc) << text; }
    void device(const fs::path& home) { fs::create_directories(home); ::setenv("OSCAIRN_DATA_HOME", home.c_str(), 1); }
    std::vector<Control::LibraryItem> ofType(Session& s, const std::string& type) { Control::LibraryQuery q; q.types = {type}; return s.libraryQuery(q).items; }
    std::optional<Control::LibraryType> known(Session& s, const std::string& id)
    {
        for(const auto& t : s.libraryTypes()) if(t.id == id) return t;
        return std::nullopt;
    }
    bool refused(const std::function<void()>& f) { try { f(); return false; } catch(const std::exception&) { return true; } }
    const std::string patternType = R"({"format":"oscairn.type","version":1,"id":"com.example.grooves.pattern","name":"Pattern","plural":"Patterns",
        "recognize":{"folder":".ogroove","document":"groove.json","format":"com.example.grooves.pattern","version":1},"storage":"managed","folder":"Grooves","identity":"id"})";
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
    void pack(const fs::path& archive, const std::string& id, const std::vector<std::pair<std::string, std::string>>& files, const std::vector<Package::Item>& items)
    {
        state_files::TemporaryDirectory stage;
        for(const auto& [path, text] : files) write(stage.path / path, text);
        Package p; p.id = id; p.name = id; p.kind = "library"; p.items = items;
        test::writeLibrary4(archive, p, stage.path);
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
              {"Grooves/Basic.ogroove/groove.json", groove("1111aaaa2222bbbb", "Basic")}, {"Grooves/Shuffle.ogroove/groove.json", groove("3333cccc4444dddd", "Shuffle")}},
             {{"com.example.grooves.pattern", "1111aaaa2222bbbb", "Basic", "Grooves/Basic.ogroove"}, {"com.example.grooves.pattern", "3333cccc4444dddd", "Shuffle", "Grooves/Shuffle.ogroove"}});
        // Only under its own ID, and never over Oscairn's folders.
        pack(temp.path / "Elsewhere.olib", "com.example.other", {{"Types/com.example.other/pattern.json", patternType}}, {});
        check(refused([&] { readPackage(temp.path / "Elsewhere.olib", {}); }), "a type not under its package's ID is refused");
        std::string sounds = patternType;
        sounds.replace(sounds.find("\"folder\":\"Grooves\""), 18, "\"folder\":\"Sounds\"");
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
            check(copy.size() == 1 && copy[0].name == "Basic mine" && fs::path(copy[0].path).parent_path() == temp.path / "a/Grooves", "the user's own copy in the type's folder, editable");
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
            write(temp.path / "assets/Types/com.example.models/model.json", R"({"format":"oscairn.type","version":1,"id":"com.example.models.model","name":"Model","plural":"Models","recognize":{"folder":".omodel","document":"model.json","format":"com.example.models.model"},"storage":"managed","folder":"Models","identity":"id"})");
            Session s(48000, 64);
            check(s.assetItems("com.example.models.model", 0).items.empty(), "assets.items starts empty for a known type");
            write(temp.path / "assets/Models/One.omodel/model.json", model("same-id", "Alpha", 1, "one"));
            s.libraryRescan();
            const auto one = s.assetItems("com.example.models.model", 0);
            check(one.items.size() == 1, "assets.items lists one item");
            const auto before_aux = one.items[0].hash;
            write(temp.path / "assets/Models/One.omodel/payload.txt", "auxiliary");
            s.libraryRescan();
            const auto refreshed = s.assetItems("com.example.models.model", 0);
            check(refreshed.items.size() == 1 && refreshed.items[0].hash != before_aux &&
                  refreshed.items[0].hash == managedContentHash(refreshed.items[0].path),
                  "assets.items refreshes a managed hash when only an auxiliary file changes");
            write(temp.path / "assets/Models/Two.omodel/model.json", model("same-id", "Beta", 2, "two"));
            s.libraryRescan();
            const auto two = s.assetItems("com.example.models.model", 0);
            check(two.items.size() == 2 && two.items[0].id == two.items[1].id && two.items[0].hash != two.items[1].hash &&
                  ((two.items[0].version == 1 && two.items[1].version == 2) || (two.items[0].version == 2 && two.items[1].version == 1)),
                  "assets.items keeps duplicate IDs with different versions and hashes");
            check(s.assetItems("com.example.models.model", 1).items.size() == 1, "maxVersion filters documents above it");
#ifndef _WIN32
            // RFC 0052 hashes the item-folder path, not a symlink's target.
            const auto linkedDocument = model("link-id", "Link", 1, "same");
            write(temp.path / "assets/Models/Link.omodel/model.json", linkedDocument);
            write(temp.path / "assets/Models/Regular.omodel/model.json", linkedDocument);
            write(temp.path / "assets/target.txt", "auxiliary");
            fs::create_symlink(temp.path / "assets/target.txt", temp.path / "assets/Models/Link.omodel/payload.txt");
            write(temp.path / "assets/Models/Regular.omodel/payload.txt", "auxiliary");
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
                write(temp.path / "assets/Models" / (name + ".omodel/model.json"), model(name, name, 1, name));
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

        // A required library part holding only Types/ installs and makes its type known, with no items.
        {
            device(temp.path / "types-only");
            const std::string oldId = "com.example.grooves.pattern", newId = "com.example.typesonly.pattern";
            std::string manifest = patternType;
            for(size_t at = 0; (at = manifest.find(oldId, at)) != std::string::npos; at += newId.size()) manifest.replace(at, oldId.size(), newId);
            pack(temp.path / "TypesOnly.olib", "com.example.typesonly", {{"Types/com.example.typesonly/pattern.json", manifest}}, {});
            Session s(48000, 64);
            s.installArchive((temp.path / "TypesOnly.olib").string(), true);
            const auto type = known(s, newId);
            const auto items = s.assetItems(newId, 0);
            check(type && !type->readOnly && items.items.empty() && !items.truncated, "a Types-only required library part installs and its type is known");
        }
        // Format 4 installs the required init library as <package>.init. Its declared type is
        // owned by the package, not by that library part, and must survive until the part goes.
        {
            const std::string typeId = "org.example.organ.voicing";
            const std::string voicing = R"({"format":"oscairn.type","version":1,"id":"org.example.organ.voicing","name":"Voicing","plural":"Voicings","recognize":{"folder":".ovoicing","document":"voicing.json","format":"org.example.organ.voicing"},"storage":"managed","folder":"Voicings","identity":"id"})";
            const auto home = temp.path / "format4-orphans";
            const auto manifest = home / "Types/org.example.organ/org.example.organ.voicing.json";
            auto seed = [&](const std::string& library, bool declares) {
                std::string manifestJson = "{\"id\":\"" + library + "\",\"name\":\"Example\"";
                if(declares) manifestJson += ",\"files\":{\"Types/org.example.organ/org.example.organ.voicing.json\":\"hash\"}";
                manifestJson += "}";
                write(home / "Libraries" / library / "library.json", manifestJson);
                write(manifest, voicing);
            };
            removeItemType(typeId);
            seed("org.example.organ.init", false);
            {
                Library library(home);
                library.forgetOrphans();
                check(fs::exists(manifest) && itemType(typeId).has_value(), "a Format 4 init library keeps its owner's type manifest and registration");
            }
            fs::remove_all(home / "Libraries/org.example.organ.init");
            {
                Library library(home);
                library.forgetOrphans();
                check(!fs::exists(manifest) && !itemType(typeId).has_value(), "with the init library gone and no items, the orphan type is forgotten");
            }
            seed("org.example.organ.examples", true);
            {
                Library library(home);
                library.forgetOrphans();
                check(fs::exists(manifest) && itemType(typeId).has_value(), "a non-init Format 4 part with a Types/ manifest keeps the owner type");
            }
            fs::remove_all(home / "Libraries/org.example.organ.examples");
            {
                Library library(home);
                library.forgetOrphans();
                check(!fs::exists(manifest) && !itemType(typeId).has_value(), "removing that part forgets the orphan type");
            }
            removeItemType(typeId);
            seed("org.example.organ-extra", false);
            {
                Library library(home);
                library.forgetOrphans();
                check(!fs::exists(manifest) && !itemType(typeId).has_value(), "a library ID sharing only a prefix without a dot does not keep the type alive");
            }
            removeItemType(typeId);
        }

        // Device C: a type stored in place indexes the folders chosen, where they are.
        {
            device(temp.path / "c");
            pack(temp.path / "Tracks.olib", "com.example.tracks",
                 {{"Types/com.example.tracks/track.json", R"({"format":"oscairn.type","version":1,"id":"com.example.tracks.track","name":"Track","plural":"Tracks","recognize":{"extensions":[".wav"]},"storage":"in-place","folder":"Tracks","identity":"path"})"}}, {});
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
