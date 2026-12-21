// SPDX-License-Identifier: AGPL-3.0-or-later
#pragma once

struct json_value_s;

namespace oscairn::detail
{
    // RFC 0052 item 3: the saved dependencies.items list, checked against the document's nodes.
    void checkDocumentDependencies(const json_value_s* document);
}
