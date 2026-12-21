// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The oscairn.layout file format (docs/layout-file.md, docs/layout-file.schema.json): a plugin's
// screen as versioned data, one file per screen mode, validated at the plugin check so the file
// cannot crash the Rust UI that renders it (RFC 0048, "Layout files"). This header is the
// reference implementation of the format's validation. The format names Oscairn's elements
// (knob, slider, drawbar, switch, list, stepper, range, label, image, table, detail, view) and binds parameters by module
// path, oscairn.ui field and index; every reference must resolve to a parameter the plugin
// really declares.
#pragma once
#include "oscairn/control.h"
#include <filesystem>
#include <set>
#include <string>
#include <vector>


namespace oscairn
{
    // Validates one layout file's text against the oscairn.layout schema and a plugin's real
    // parameters: the format and version, the screen (a mode the RFC defines, with a minimum
    // size), every element, every rich view name, and every parameter reference (a binding, a
    // table's rows, a detail's bindings and a visibility rule's condition) resolving to a
    // parameter the plugin declares. Returns the first problem, naming the file, the JSON path
    // and the trouble, as "<file>: <path> <problem>"; empty when the layout is valid.
    std::string layoutError(const std::string& text, const std::string& file, const std::vector<Control::ParamInfo>& parameters);

    // The same check with picker IDs shared across a plugin's layout files (RFC 0052): the set is
    // updated only when this file is valid, so a refused file cannot make a later file look duplicated.
    std::string layoutError(const std::string& text, const std::string& file, const std::vector<Control::ParamInfo>& parameters, std::set<std::string>& pickerIds);

    // Whether a plugin id can name its own layout folder, Layouts/<id>/ (#699): ASCII letters,
    // digits, '.', '-' and '_', 1 to 128 bytes, not dots only. A plugin's id is outside input, so
    // no separator or ".." reaches the path. Not ending in a dot or a space, not a Windows device
    // name, and never "widgets" in any case, the plain layouts' widget folder (RFC 0051).
    // oscairn_layout::folder_name_ok is the same rule.
    bool layoutFolderName(const std::string& id);
    // The folder a plugin's layout files are read from (docs/layout-file.md "Where the files
    // live"): Layouts/<id>/ beside the build when the bundle has a folder of exactly that name
    // (compared as listed, whatever the file system's case rule) that is not a link, else the plain
    // Layouts/ that every plugin of the bundle without its own folder shares. Beside the build: in
    // the build folder, or in the folder holding a build file. oscairn_layout::folder is the same.
    std::filesystem::path layoutFolder(const std::filesystem::path& build, const std::string& id);
    // The file a widget element's "source" names, within the folder of the layout that uses it
    // (layoutFolder's answer): a relative path under that folder's widgets/, of plain names only,
    // so a layout reaches its own widgets and never another plugin's folder. Empty: refused.
    // oscairn_layout::widget_file is the same.
    std::filesystem::path layoutWidgetFile(const std::filesystem::path& folder, const std::string& source);
    // RFC 0052's item-picker elements of a plugin's layouts (layoutFolder's *.json files, by name, never through a link),
    // each id once (the first), at most 64: what the control layer reads for assets.chosen and assets.choose. A file
    // that is not JSON, and an element whose fields the layout check would refuse, are left out. param: the filter's
    // parameter, CLAP_INVALID_ID without a filter. oscairn_control's layout_pickers is the same.
    struct LayoutPicker { std::string id, type, none = "Oscairn", label; uint32_t maxVersion = 0; std::string field; uint32_t param = UINT32_MAX; };
    std::vector<LayoutPicker> layoutPickers(const std::filesystem::path& build, const std::string& id);
    // Whether two names are the same but for ASCII case: a folder a case-insensitive file system
    // would match, and a case-sensitive one would not.
    bool layoutNamesAlike(const std::string& a, const std::string& b);
}
