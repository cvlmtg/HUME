;;; core:lsp/locations.scm — the locations drawer. See docs/architecture.md.

;; A non-null goto or references result as a list of locations.
(define (lsp/response-locations res)
  (if (json-array? res) (json-list res) (list res)))

;; Logs `message` when the answer held no locations.
(define (lsp/report-not-found! locations message)
  (when (null? locations) (log! 'info message)))

;; Warns once when `count` locations of an answer name no place to jump to.
(define (lsp/report-skipped! what count)
  (when (> count 0)
    (log! 'warning (string-append "lsp " what ": skipped " (number->string count)
                               (if (= count 1) " location" " locations")
                               " HUME cannot jump to"))))

;; Every location in an `lsp-request-all!` answer, in server order.
(define (lsp/answer-locations results)
  (append-map lsp/response-locations (lsp/answers results)))

(define (lsp/place-display place working-dir)
  (string-append (path->display (hashmap-ref place 'path) #:relative working-dir) ":"
                 (lsp/format-position (hashmap-ref place 'line)
                                      (hashmap-ref place 'grapheme-col-or-wire))))

;; The drawer row: `lsp/place-display`, its column dimmed when that is a wire count.
(define (lsp/place-row place)
  (let ((text (lsp/place-display place (cwd))))
    (if (hashmap-ref place 'buffer)
        text
        (let* ((end (string-length text))
               (column (lsp/format-column (hashmap-ref place 'grapheme-col-or-wire))))
          (hash 'text text
                'spans (list (hash 'start-char (- end (string-length column)) 'end-char end
                                   'scope "comment")))))))

;; `counts` and `lines` are keyed by buffer; `lsp/set-places!` fills them.
(define-record-type <lsp/locations-session>
  (lsp/locations-session drawer tracked pane method shape not-found seq counts lines stale)
  lsp/locations-session?
  (drawer lsp/locations-session-drawer)
  (tracked lsp/locations-session-tracked)
  (pane lsp/locations-session-pane)
  (method lsp/locations-session-method)
  (shape lsp/locations-session-shape)
  (not-found lsp/locations-session-not-found)
  (seq lsp/locations-session-seq set-lsp/locations-session-seq!)
  (counts lsp/locations-session-counts set-lsp/locations-session-counts!)
  (lines lsp/locations-session-lines set-lsp/locations-session-lines!)
  (stale lsp/locations-session-stale set-lsp/locations-session-stale!))

;; The open list's session, or #f: one at a time, since the drawer is one slot.
(define lsp/*locations* #f)

(define (lsp/end-locations-session!)
  (when lsp/*locations*
    (untrack-position! (lsp/locations-session-tracked lsp/*locations*))
    (set! lsp/*locations* #f)))

(define (lsp/close-locations!)
  (when lsp/*locations*
    (drawer-close! (lsp/locations-session-drawer lsp/*locations*))
    (lsp/end-locations-session!)))

(define (lsp/locations-on-select place drawer)
  (cond
    (place (lsp/jump-to! (hashmap-ref place 'location)))
    ((and lsp/*locations* (equal? (lsp/locations-session-drawer lsp/*locations*) drawer))
     (lsp/end-locations-session!))))

;; Makes `session` list `places`, with each buffer's line count and row lines by buffer.
(define (lsp/set-places! session pane places)
  (let loop ((places places)
             (counts (hash (pane-buffer pane) (buffer-line-count pane)))
             (lines (hash)))
    (if (null? places)
        (begin
          (set-lsp/locations-session-counts! session counts)
          (set-lsp/locations-session-lines! session lines)
          (set-lsp/locations-session-stale! session #f))
        (let ((buffer (hashmap-ref (car places) 'buffer)))
          (if buffer
              (loop (cdr places)
                    (if (hashmap-contains? counts buffer)
                        counts
                        (hashmap-set counts buffer (buffer-line-count buffer)))
                    (hashmap-set lines buffer (cons (hashmap-ref (car places) 'line)
                                                    (or (hashmap-ref/default lines buffer #f) '()))))
              (loop (cdr places) counts lines))))))

;; `tracked` is the request's position; `shape` maps position params to request params.
(define (lsp/show-locations! pane tracked places method shape not-found)
  (lsp/end-locations-session!)
  (let ((drawer (drawer-show-list! (focused-pane) (lsp/payload-rows lsp/place-row places)
                                   lsp/locations-on-select)))
    (when drawer
      (keep-tracked-position! tracked)
      (let ((session (lsp/locations-session drawer tracked pane method shape not-found 0
                                            #f #f #f)))
        (lsp/set-places! session pane places)
        (set! lsp/*locations* session)))))

;; ── Refresh ──

(define (lsp/swap-locations! session places)
  (if (lsp/refresh-drawer-list! (lsp/locations-session-drawer session) lsp/place-row places
                                lsp/locations-on-select cdr)
      (lsp/set-places! session (lsp/locations-session-pane session) places)
      (lsp/end-locations-session!)))

(define (lsp/apply-locations! drawer seq err results)
  (let ((session lsp/*locations*))
    (when (and session (equal? (lsp/locations-session-drawer session) drawer)
               (= (lsp/locations-session-seq session) seq))
      ((lsp/on-answers "locations"
         (lambda (results)
           ;; No server answered: the rows shown are still the best known.
           (unless (lsp/none-answered? results)
             (let* ((locations (lsp/answer-locations results))
                    (merged (lsp-locations->merged-places locations))
                    (places (hashmap-ref merged 'places)))
               (if (null? places)
                   (begin
                     (lsp/close-locations!)
                     (lsp/report-skipped! "locations" (hashmap-ref merged 'skipped))
                     (lsp/report-not-found! locations (lsp/locations-session-not-found session)))
                   (lsp/swap-locations! session places))))))
       err results))))

(define lsp/locations-key (lsp-supersede-key))

(define (lsp/refresh-locations!)
  (when lsp/*locations*
    (let* ((session lsp/*locations*)
           (params (and (drawer-selection (lsp/locations-session-drawer session))
                        (tracked-position-params (lsp/locations-session-tracked session)))))
      (if (not params)
          (lsp/end-locations-session!)
          (let ((seq (+ 1 (lsp/locations-session-seq session)))
                (drawer (lsp/locations-session-drawer session)))
            (set-lsp/locations-session-seq! session seq)
            (lsp-request-all! (lsp/locations-session-pane session) (lsp/locations-session-method session)
                          ((lsp/locations-session-shape session) params)
                          (lambda (err results) (lsp/apply-locations! drawer seq err results))
                          #:allow-stale #t #:supersede lsp/locations-key))))))

(define lsp/refresh-locations (debounce 300 lsp/refresh-locations!))

;; Whether a hunk of `changes` covers one of `lines` or shifts lines at or above one.
(define (lsp/hunks-move-rows? changes lines)
  (any (lambda (h)
         (let* ((start (hashmap-ref h 'old-start-line))
                (end (hashmap-ref h 'old-end-line))
                (shifts (not (= (- end start)
                                (- (hashmap-ref h 'new-end-line) (hashmap-ref h 'new-start-line))))))
           (any (lambda (line) (and (<= start line) (or shifts (< line end)))) lines)))
       changes))

(define (lsp/locations-text-changed buffer changes)
  (when lsp/*locations*
    (let* ((session lsp/*locations*)
           (counts (lsp/locations-session-counts session)))
      (when (and (hashmap-contains? counts buffer)
                 (or (lsp/locations-session-stale session)
                     (not changes)
                     (not (= (buffer-line-count buffer) (hashmap-ref counts buffer)))
                     (lsp/hunks-move-rows?
                       changes (or (hashmap-ref/default (lsp/locations-session-lines session) buffer #f) '()))))
        (set-lsp/locations-session-stale! session #t)
        (lsp/refresh-locations)))))

(register-hook! 'on-text-changed lsp/locations-text-changed)
