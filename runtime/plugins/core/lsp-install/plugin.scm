;;; core:lsp-install — plugin.scm (see README.md).

(include "lib/catalog.scm")
(include "lib/receipts.scm")
(include "lib/register.scm")
(include "lib/platform.scm")
(include "lib/blocker.scm")
(include "lib/discovery.scm")

(lsp-install/register-installed-servers!)
