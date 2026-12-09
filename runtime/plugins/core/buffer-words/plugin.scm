;;; core:buffer-words

;; ── Config ────────────────────────────────────────────────────────────────────

(define bw/cfg (plugin-config))
(define bw/match (call! "stdlib/config-enum" "core:buffer-words" bw/cfg 'match 'string '(string fuzzy)))
(define bw/chars-per-tick (call! "stdlib/config-integer" "core:buffer-words" bw/cfg 'chars 8000 1))

;;; Not 0 — see README.md's "Design decisions".
(define bw/tick-delay-ms 16)

;;; See README.md's "Updating after an edit".
(define bw/max-word-checks 32)

;; ── State ─────────────────────────────────────────────────────────────────────

(define bw/*buffers* (box (hashmap (make-default-comparator))))

;;; SSOT for a buffer's starting shape — see README.md's "Double-buffered cache".
(define (bw/fresh-entry)
  (hashmap (make-default-comparator) "words" #f "set" #f "seen" #f "building" #f "timer" #f "live-id" #f))

(define (bw/entry pane)
  (hashmap-ref/default (unbox bw/*buffers*) (buffer-key pane) #f))

(define (bw/install! pane entry)
  (set-box! bw/*buffers* (hashmap-set (unbox bw/*buffers*) (buffer-key pane) entry)))

;;; Cancels `entry`'s pending tick, if any — see README.md's "Staleness".
(define (bw/cancel-timer! entry)
  (let ([timer (hashmap-ref entry "timer")])
    (when timer (cancel-timer! timer))))

(define (bw/forget! pane)
  (let ([entry (bw/entry pane)])
    (when entry (bw/cancel-timer! entry)))
  (set-box! bw/*buffers* (hashmap-delete (unbox bw/*buffers*) (buffer-key pane))))

;; ── Scanning ──────────────────────────────────────────────────────────────────

;;; The other-case form of `w`'s first letter, or `#f` when not "plain" enough
;;; to flip safely — see README.md's "Case twins".
(define (bw/case-twin w)
  (let ([rest (substring w 1 (string-length w))])
    (and (equal? rest (string-downcase rest))
         (let* ([head (string-ref w 0)]
                [flipped (if (equal? (char-upcase head) head) (char-downcase head) (char-upcase head))]
                [twin (string-append (string flipped) rest)])
           (and (not (equal? twin w)) twin)))))

;;; Inserts `w` into `set` plus its case twin (`bw/case-twin`) — see README.md's "Case twins".
(define (bw/add-word set w)
  (if (set-contains? set w)
      set
      (let ([twin (bw/case-twin w)])
        (if twin
            (set-adjoin (set-adjoin set w) twin)
            (set-adjoin set w)))))

(define (bw/add-words set words)
  (fold (lambda (w s) (bw/add-word s w)) set words))

;;; Every word of `lines`, split in one call — see README.md's "Non-ASCII words".
(define (bw/split-lines pane lines)
  (call! "stdlib/split-words" pane (string-join lines "\n")))

;;; Every word of lines `lo` (inclusive) to `hi` (exclusive).
(define (bw/window-words pane lo hi)
  (if (< lo hi)
      (bw/split-lines pane (buffer-lines pane #:range (hashmap (make-default-comparator) 'start-line lo 'end-line hi)))
      '()))

;;; 0-indexed cursor line, or the top of the buffer when no pane shows it — see README.md's "Anchor line".
(define (bw/anchor-line pane)
  (let ([panes (buffer-panes pane)])
    (if (null? panes) 0 (buffer-cursor-line (car panes)))))

;; ── Updating after an edit ────────────────────────────────────────────────────

;;; Every line of `changes`' hunks under `key` ('old-lines or 'new-lines).
(define (bw/hunk-lines changes key)
  (concatenate (map (lambda (h) (hashmap-ref h key)) changes)))

(define (bw/line-chars lines)
  (fold (lambda (line n) (+ n (string-length line))) 0 lines))

;;; `words` plus each one's case twin — see README.md's "Case twins".
(define (bw/with-twins words)
  (fold (lambda (w acc)
           (let ([twin (bw/case-twin w)])
             (if twin (cons w (cons twin acc)) (cons w acc))))
         '() words))

;;; Whether `w` or its case twin still occurs as a word — see README.md's "Updating after an edit".
(define (bw/present? pane w)
  (let* ([head (string-ref w 0)]
         [twin (bw/case-twin w)]
         [form (if (and twin (not (equal? head (char-downcase head)))) twin w)])
    (and (buffer-search pane (regex (word-search-pattern pane form))) #t)))

;;; `set` updated for `changes`: `set` itself when no word joins or leaves,
;;; `#f` when a restarted walk costs less — see README.md's "Updating after an edit".
(define (bw/updated-set set pane changes)
  (if (null? changes)
      set
      (let ([old-lines (bw/hunk-lines changes 'old-lines)]
            [new-lines (bw/hunk-lines changes 'new-lines)])
        (and (<= (+ (bw/line-chars old-lines) (bw/line-chars new-lines)) bw/chars-per-tick)
             (let* ([new-words (list->set (make-default-comparator) (bw/split-lines pane new-lines))]
                    [candidates (filter (lambda (w) (and (set-contains? set w)
                                                         (not (set-contains? new-words w))))
                                        (set->list (list->set (make-default-comparator) (bw/split-lines pane old-lines))))])
               (and (<= (length candidates) bw/max-word-checks)
                    (let* ([gone (filter (lambda (w) (not (bw/present? pane w))) candidates)]
                           [kept (if (null? gone)
                                     set
                                     ;; See README.md's "Implementation notes" for the intersection.
                                     (set-difference
                                       set (set-intersection set (list->set (make-default-comparator) (bw/with-twins gone)))))])
                      (bw/add-words kept (set->list new-words)))))))))

;;; Walk position `p`, a line of the text before `changes`, in the text after
;;; them. `side` is 'forward or 'backward, the end of a hunk spanning `p` it
;;; lands on — see README.md's "Updating after an edit".
(define (bw/shift-line changes p side)
  (let ([above (fold (lambda (h acc) (if (< (hashmap-ref h 'old-start-line) p) h acc)) #f changes)])
    (cond [(not above) p]
          [(<= (hashmap-ref above 'old-end-line) p)
           (+ p (- (hashmap-ref above 'new-end-line) (hashmap-ref above 'old-end-line)))]
          [(equal? side 'forward) (hashmap-ref above 'new-end-line)]
          [else (hashmap-ref above 'new-start-line)])))

;; ── Walking ───────────────────────────────────────────────────────────────────

;;; Pure — see README.md's "Double-buffered cache"; `bw/walk!` installs and pushes.
(define (bw/finish-entry entry building)
  (hashmap-set
    (hashmap-set
      (hashmap-set
        (hashmap-set entry "words" (set->list building))
        "set" building)
      "building" #f)
    "timer" #f))

;;; Pushes `entry`'s finished word list to the open menu, if any — see README.md's
;;; "Answering a trigger".
(define (bw/push-finished-answer! pane entry)
  (let ([id (hashmap-ref entry "live-id")])
    (when id
      (completion-emit! id (hashmap-ref entry "words"))
      (bw/install! pane (hashmap-set entry "live-id" #f)))))

;;; End line (exclusive) of the forward window from `line` — see README.md's "Character budget".
(define (bw/forward-end pane line total len)
  (if (>= line total)
      total
      (let ([target (+ (line->char-offset pane line) bw/chars-per-tick)])
        (if (>= target len)
            total
            (max (+ line 1) (char-offset->line pane target))))))

;;; Start line of the backward window ending before `hi` — see README.md's "Character budget".
(define (bw/backward-start pane hi total len)
  (if (<= hi 0)
      0
      (let ([target (- (if (< hi total) (line->char-offset pane hi) len) bw/chars-per-tick)])
        (if (<= target 0)
            0
            (min (- hi 1) (+ (char-offset->line pane (- target 1)) 1))))))

;;; One walk tick, caught up with any edit since the last one — see README.md's
;;; "Cursor-outward, line-windowed indexing" and "Updating after an edit".
(define (bw/walk! pane fwd-from bwd-from)
  (let* ([entry (bw/entry pane)]
         [now (buffer-generation pane)]
         [changes (buffer-changes-since pane (hashmap-ref entry "seen"))]
         [caught-up (and changes (bw/updated-set (hashmap-ref entry "building") pane changes))])
    (if (not caught-up)
        (bw/reindex! pane)
        (let* ([fwd-line (bw/shift-line changes fwd-from 'forward)]
               [total (buffer-line-count pane)]
               [len (buffer-char-count pane)]
               [fwd-hi (bw/forward-end pane fwd-line total len)]
               [bwd-hi (min (bw/shift-line changes bwd-from 'backward) total)]
               [bwd-lo (bw/backward-start pane bwd-hi total len)]
               [building (bw/add-words (bw/add-words caught-up (bw/window-words pane fwd-line fwd-hi))
                                       (bw/window-words pane bwd-lo bwd-hi))]
               [current (hashmap-set entry "seen" now)])
          (if (and (>= fwd-hi total) (<= bwd-lo 0))
              (let ([finished (bw/finish-entry current building)])
                (bw/install! pane finished)
                (bw/push-finished-answer! pane finished))
              (bw/install! pane
                (hashmap-set (hashmap-set current "building" building)
                             "timer" (after! bw/tick-delay-ms
                                       (lambda () (bw/walk! pane fwd-hi bwd-lo))))))))))

;;; Cancels any in-flight walk and restarts it fresh — see README.md's
;;; "Staleness".
(define (bw/reindex! pane)
  (let ([entry (or (bw/entry pane) (and (buffer-live? pane) (bw/fresh-entry)))])
    (when entry
      (bw/cancel-timer! entry)
      (let ([anchor (bw/anchor-line pane)])
        (bw/install! pane
          (hashmap-set (hashmap-set entry "building" (set (make-default-comparator))) "seen" (buffer-generation pane)))
        (bw/walk! pane anchor anchor)))))

;;; Brings `pane`'s complete index up to date after edits; a running walk
;;; catches up on its own — see README.md's "Updating after an edit".
(define (bw/refresh! pane)
  (let ([entry (bw/entry pane)])
    (unless (and entry (hashmap-ref entry "building"))
      (let* ([changes (and entry (buffer-changes-since pane (hashmap-ref entry "seen")))]
             [set (and changes (hashmap-ref entry "set"))]
             [updated (and changes (bw/updated-set set pane changes))])
        (if (not updated)
            (bw/reindex! pane)
            (let ([current (hashmap-set entry "seen" (buffer-generation pane))])
              (bw/install! pane (if (eq? updated set) current (bw/finish-entry current updated)))))))))

;; ── Lifecycle ─────────────────────────────────────────────────────────────────

(register-hook! 'on-buffer-open
  (lambda (pane)
    (bw/forget! pane)
    (bw/reindex! pane)))

;;; See README.md's "Updating after an edit" for the keying.
(define bw/schedule-refresh!
  (debounce-by 150 bw/refresh! #:key (lambda (p . _) (buffer-key p))))

(register-hook! 'on-text-changed
  (lambda (pane changes) (bw/schedule-refresh! pane)))

(register-hook! 'on-buffer-close
  (lambda (pane) (bw/forget! pane)))

;;; Reindexes every open buffer on a global `word-chars` change — see README.md's "`word-chars` invalidation".
(register-hook! 'on-option-change
  (lambda (key value)
    (when (equal? key "word-chars")
      (for-each bw/reindex! (buffers)))))

;; ── Completion source ─────────────────────────────────────────────────────────

;;; Answers from the cache `bw/walk!` builds, stashing `id` for `bw/push-finished-answer!`
;;; while a walk runs — see README.md's "Double-buffered cache" and "Answering a trigger".
(register-completion-source! "buffer-words"
  (lambda (id pane prefix)
    (let* ([entry (bw/entry pane)]
           [building (and entry (hashmap-ref entry "building"))])
      (when entry
        (bw/install! pane (hashmap-set entry "live-id" (and building id))))
      (completion-emit! id
                        (or (and entry (hashmap-ref entry "words"))
                            (and building (set->list building))
                            '())
                        #:more (and building #t))))
  #:target 'buffer #:match bw/match)
