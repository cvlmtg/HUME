;;; core:lsp/diagnostics.scm — diagnostics. See docs/decorations.md.

;; ── Helpers ──────────────────────────────────────────────────────────────────

(define (lsp/first-line text)
  (let ((at (string-contains text "\n")))
    (if at (substring text 0 at) text)))

(define (lsp/first-after diags head)
  (or (find (lambda (d) (> (hashmap-ref d 'start-char) head)) diags)
      (car diags)))

(define (lsp/last-before diags head)
  (or (fold (lambda (d found) (if (< (hashmap-ref d 'start-char) head) d found)) #f diags)
      (last diags)))

(define (lsp/diag-jump-to! buffer d)
  (lsp/jump-to! (hash 'target buffer 'char-offset (hashmap-ref d 'start-char))))

;; `pick` is `lsp/first-after` or `lsp/last-before`.
(define (lsp/diag-jump! pane pick)
  (let ((diags (buffer-diagnostics pane)))
    (if (null? diags)
        (log! 'info "No diagnostics")
        (let ((target (pick diags (call! "stdlib/cursor-char-offset" (pane-selections pane)))))
          (lsp/diag-jump-to! pane target)
          (popup-show! (focused-pane) (hashmap-ref target 'message) #:kind 'scrollable)))))

;; ── Commands ─────────────────────────────────────────────────────────────────

(define-command! "lsp/goto-next-diagnostic"
  "Jump to the next diagnostic, wrapping around."
  (lambda (pane) (lsp/diag-jump! pane lsp/first-after)))

(define-command! "lsp/goto-prev-diagnostic"
  "Jump to the previous diagnostic, wrapping around."
  (lambda (pane) (lsp/diag-jump! pane lsp/last-before)))

;; The tool the server names on the diagnostic, else the server's own name.
(define (lsp/diag-origin d)
  (or (hashmap-ref d 'source) (lsp-server-name (hashmap-ref d 'server))))

(define (lsp/diag-row d)
  (let* ((severity (hashmap-ref d 'severity))
         (glyph (diagnostic-glyph severity)))
    (hash 'text (string-append
                 glyph " "
                 (lsp/format-position (hashmap-ref d 'start-line) (hashmap-ref d 'grapheme-col)) " "
                 (lsp/diag-origin d) ": "
                 (lsp/first-line (hashmap-ref d 'message)))
          'spans (list (hash 'start-char 0 'end-char (string-length glyph)
                             'scope (string-append "diagnostic." (symbol->string severity)
                                                   ".message-text"))))))

(define-record-type <lsp/diag-drawer>
  (lsp/diag-drawer buffer token)
  lsp/diag-drawer?
  (buffer lsp/diag-drawer-buffer)
  (token lsp/diag-drawer-token))

(define lsp/*diag-drawer* #f)

(define (lsp/diag-select-callback buffer)
  (lambda (d drawer)
    (when d
      (lsp/diag-jump-to! buffer d))))

(define-typed-command! "diagnostics" "List this buffer's diagnostics."
  (lambda (pane)
    (let ((diags (buffer-diagnostics pane)))
      (if (null? diags)
          (log! 'info "No diagnostics")
          (let ((token (drawer-show-list! pane (lsp/payload-rows lsp/diag-row diags)
                                          (lsp/diag-select-callback pane))))
            (when token
              (set! lsp/*diag-drawer* (lsp/diag-drawer (pane-buffer pane) token))))))))

(define (lsp/diag-best-match old new-diags)
  (let ((old-msg (hashmap-ref old 'message))
        (old-sev (hashmap-ref old 'severity))
        (old-line (hashmap-ref old 'start-line)))
    (let loop ((rest new-diags) (i 0) (best #f) (best-dist #f))
      (if (null? rest)
          best
          (let* ((d (car rest))
                 (dist (and (equal? (hashmap-ref d 'message) old-msg)
                            (eq? (hashmap-ref d 'severity) old-sev)
                            (abs (- (hashmap-ref d 'start-line) old-line)))))
            (if (and dist (or (not best-dist) (< dist best-dist)))
                (loop (cdr rest) (+ i 1) i dist)
                (loop (cdr rest) (+ i 1) best best-dist)))))))

(define (lsp/refresh-diagnostics-drawer! buffer diags)
  (let ((drawer lsp/*diag-drawer*))
    (when (and drawer (equal? buffer (lsp/diag-drawer-buffer drawer)))
      (let ((token (lsp/diag-drawer-token drawer)))
        (cond
          ((null? diags) (drawer-close! token) (set! lsp/*diag-drawer* #f))
          ((not (lsp/refresh-drawer-list! token lsp/diag-row diags (lsp/diag-select-callback buffer)
                  (lambda (selection)
                    (or (lsp/diag-best-match (car selection) diags) (cdr selection)))))
           (set! lsp/*diag-drawer* #f)))))))

;; ── Diagnostic decorations: EOL summary + gutter signs ──────────────────────
;; See docs/decorations.md.

(define lsp/diagnostics-source "lsp-diagnostics")

(define lsp/*sign-priority* 10)

(define (lsp/severity-scope severity)
  (string-append (symbol->string severity) ".diagnostic.inline"))

(define (lsp/more-severe? a b)
  (< (hashmap-ref a 'severity-rank) (hashmap-ref b 'severity-rank)))

(define lsp/*inline-scopes* (make-vector 4 #f))

(define lsp/*sign-scopes* (make-vector 4 #f))

;; The scope `scope-of` makes of the severity of `d`, a diagnostic of `rank`, kept in `scopes`.
(define (lsp/rank-scope scopes rank d scope-of)
  (or (vector-ref scopes rank)
      (let ((scope (scope-of (hashmap-ref d 'severity))))
        (vector-set! scopes rank scope)
        scope)))

(define (lsp/eol-entry first count worst)
  (let ((msg (lsp/first-line (hashmap-ref first 'message))))
    (hash 'line (hashmap-ref first 'start-line)
          'text (if (> count 1)
                    (string-append " [" (number->string count) "] " msg)
                    (string-append " " msg))
          'scope (lsp/rank-scope lsp/*inline-scopes* (hashmap-ref worst 'severity-rank) worst
                                 lsp/severity-scope))))

;; One entry per line of `diags`, which are start-ascending.
(define (lsp/eol-entries diags)
  (if (null? diags)
      '()
      (let loop ((rest (cdr diags))
                 (first (car diags))
                 (line (hashmap-ref (car diags) 'start-line))
                 (count 1)
                 (worst (car diags))
                 (out '()))
        (cond
          ((null? rest) (reverse (cons (lsp/eol-entry first count worst) out)))
          ((= (hashmap-ref (car rest) 'start-line) line)
           (loop (cdr rest) first line (+ count 1)
                 (if (lsp/more-severe? (car rest) worst) (car rest) worst)
                 out))
          (else
           (let ((d (car rest)))
             (loop (cdr rest) d (hashmap-ref d 'start-line) 1 d
                   (cons (lsp/eol-entry first count worst) out))))))))

;; Most severe first: `set-signs!` gives a shared line to the first entry.
(define (lsp/diagnostic-signs diags)
  (let ((by-rank (make-vector 4 '())))
    (for-each
      (lambda (d)
        (let ((rank (hashmap-ref d 'severity-rank)))
          (vector-set! by-rank rank
                       (cons (hash 'line (hashmap-ref d 'start-line) 'end-line (hashmap-ref d 'end-line)
                                   'text "●"
                                   'scope (lsp/rank-scope lsp/*sign-scopes* rank d symbol->string))
                             (vector-ref by-rank rank)))))
      diags)
    (append-map reverse (vector->list by-rank))))

(define (lsp/refresh-diagnostic-decorations! buffer diags)
  (register-sign-source! buffer lsp/diagnostics-source lsp/*sign-priority*)
  (set-eol-text! buffer lsp/diagnostics-source
    (lsp/eol-entries diags)
    #:hide-on-insert-line (not (get-option "lsp-diagnostics-on-insert-line")))
  (set-signs! buffer lsp/diagnostics-source (lsp/diagnostic-signs diags)))

(define (lsp/refresh-diagnostics! buffer)
  (let ((diags (buffer-diagnostics buffer)))
    (lsp/refresh-diagnostic-decorations! buffer diags)
    (lsp/refresh-diagnostics-drawer! buffer diags)))

(register-hook! 'on-diagnostics-changed lsp/refresh-diagnostics!)

(register-hook! 'on-option-changed
  (lambda (key value)
    (when (member key '("lsp-diagnostics-min-severity" "lsp-diagnostics-on-insert-line"))
      (for-each lsp/refresh-diagnostics! (buffers)))))

;; A buffer that stays open after its close — see docs/decorations.md's "Refresh path".
(register-hook! 'on-buffer-close
  (lambda (buffer)
    (when (buffer-live? buffer)
      (set-eol-text! buffer lsp/diagnostics-source '())
      (unregister-sign-source! buffer lsp/diagnostics-source)
      (lsp/refresh-diagnostics-drawer! buffer '()))))
