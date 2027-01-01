;;; core:paths — plugin.scm. See README.md.

(include "lib/paths.scm")
(include "lib/links.scm")

;; ── Completion ────────────────────────────────────────────────────────────────

(register-completion-source! "paths" paths/complete!
  #:target 'buffer #:priority 20 #:token-chars "!\"$%&'*+,-./:;=?@[]^`{|}~")

(set-completion-triggers! "*" "paths" (list #\/))

;; ── Following ─────────────────────────────────────────────────────────────────

(define-command! "paths/follow-link"
  "Follow the link or path under the cursor."
  paths/follow!)

(bind-key! 'normal "g o" "paths/follow-link")

;; ── For other plugins ─────────────────────────────────────────────────────────

(define-function! "paths/set-link-syntax!"
  "Set how links are recognized in buffers of a language."
  paths/set-link-syntax!)

(define-function! "paths/follow-text!"
  "Follow the link or path under the cursor as in plain text, or return #f."
  paths/follow-text!)

(define-function! "paths/open-file!"
  "Open a file, returning its buffer."
  paths/open-file!)

(define-function! "paths/open-image!"
  "Open an image's file in the system's viewer, or return #f when it is no image."
  paths/open-image!)
