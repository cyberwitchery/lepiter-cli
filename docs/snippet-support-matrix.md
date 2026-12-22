# snippet support matrix

this matrix is generated from `cargo run -p lepiter-core --example probe -- --matrix-md <kb-path>`:
one row per type in `lepiter_core::SNIPPET_TYPES`, then the types it does not handle that
the knowledge base has. "observed" counts the snippets in that knowledge base.

| source type | observed | parser mapping | render | fence language | editable | link nav | status |
|---|---:|---|---|---|---|---|---|
| `textSnippet` | 97 | `Node::Paragraph`/`Node::Heading`/`Node::Quote`/`Node::Text` | markdown-like | - | yes | yes | full |
| `quoteSnippet` | 0 | `Node::Quote` | quote block | - | no | no | full |
| `blockQuoteSnippet` | 1 | `Node::Quote` | quote block | - | no | no | full |
| `commentSnippet` | 5 | `Node::Quote` | quote block | - | no | no | full |
| `listSnippet` | 0 | `Node::List` | list block | - | no | yes | full |
| `pharoSnippet` | 14 | `Node::Code` | code block | `pharo` | yes | no | full |
| `pythonSnippet` | 1 | `Node::Code` | code block | `python` | yes | no | full |
| `javascriptSnippet` | 1 | `Node::Code` | code block | `javascript` | yes | no | full |
| `jsonSnippet` | 0 | `Node::Code` | code block | `json` | yes | no | full |
| `yamlSnippet` | 0 | `Node::Code` | code block | `yaml` | yes | no | full |
| `shellCommandSnippet` | 1 | `Node::Code` | code block | `shellcommand` | yes | no | full |
| `gemstoneSnippet` | 1 | `Node::Code` | code block | `gemstone` | yes | no | full |
| `robocoderMetamodelSnippet` | 3 | `Node::Code` | code block | `robocodermetamodel` | yes | no | full |
| `pharoLinkSnippet` | 2 | `Node::Code` (`Node::Link` with a `url`) | code block | `pharolink` | yes | with a `url` | full |
| `elementSnippet` | 1 | `Node::Code` | code block | `element` | no | no | partial |
| `linkSnippet` | 0 | `Node::Link` | link line | - | no | yes | full |
| `pictureSnippet` | 1 | `Node::Link` | link line (media reference) | - | no | yes (target-dependent) | partial |
| `youtubeSnippet` | 1 | `Node::Link` | link line (youtube url) | - | no | yes (target-dependent) | partial |
| `pharoRewrite` | 2 | `Node::Rewrite` | rewrite diff block | - | no | no | full |
| `wordSnippet` | 1 | `Node::Paragraph` | paragraph text | - | no | no | full |
| `exampleSnippet` | 1 | `Node::Paragraph` | `{{gtExample:…}}` annotation | - | no | no | full |
| `changesSnippet` | 1 | `Node::Paragraph` | `{{gtChanges:…}}` annotation | - | no | no | full |
| `wardleyMap` | 1 | `Node::Unknown` | `[[unknown: <type>]]` | - | no | no | fallback |
