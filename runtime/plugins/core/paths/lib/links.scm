;;; core:paths — links.scm. See README.md.

;; ── Opening ───────────────────────────────────────────────────────────────────

(define (paths/folder-error path)
  (string-append "paths: " path " is a folder"))

(define (paths/missing-error path)
  (string-append "paths: no file " path))

;;; The `stdlib/path-kind` of `path`, a file too when only a buffer holds it.
(define (paths/kind-or-open path)
  (or (call! "stdlib/path-kind" path)
      (and (find-buffer path) 'file)))

;;; Raises unless `kind`, the kind of `path`, is a file.
(define (paths/check-file path kind)
  (case kind
    [(file) #t]
    [(folder) (error (paths/folder-error path))]
    [else (error (paths/missing-error path))]))

(define paths/image-suffixes
  '(".png" ".jpg" ".jpeg" ".gif" ".webp" ".bmp" ".ico" ".avif" ".tif" ".tiff"))

(define (paths/image? path)
  (let ([lower (string-downcase path)])
    (any (lambda (suffix) (string-suffix? suffix lower)) paths/image-suffixes)))

;;; The buffer of the file at `path`, or `#f` for an image, which the system's viewer shows. See
;;; README.md's "Opening".
(define (paths/open-file! path)
  (cond
    [(paths/image? path)
     (paths/check-file path (call! "stdlib/path-kind" path))
     (call! "stdlib/open-externally!" path)
     #f]
    [else
     (paths/check-file path (paths/kind-or-open path))
     (open-buffer! path)]))

;; ── Places ────────────────────────────────────────────────────────────────────

;;; Where a path and its position end in a line. `split-path-position` tells the two apart.
(define paths/place-pattern (regex (string-append paths/path-run "(?::[0-9]+(?::[0-9]+)?:?)?")))

(define (paths/dot? c) (char=? c #\.))

;;; The ways to read `text` as a path and its position, `(path number ...)` each, in the order
;;; they are tried. See README.md's "Places".
(define (paths/readings text)
  (let* ([whole (list text)]
         [split (or (split-path-position text) whole)]
         [path (car split)])
    (if (string-skip path (lambda (c) (or (paths/dot? c) (paths/slash? c))))
        (delete-duplicates
          (list whole split (cons (string-trim-right path paths/dot?) (cdr split))))
        '())))

;;; What a reading names: an absolute path, its kind and the numbers of its position.
(define-record-type <paths/place>
  (paths/place path kind numbers)
  paths/place?
  (path paths/place-path)
  (kind paths/place-kind)
  (numbers paths/place-numbers))

;;; The place of the first of `readings` that names one of `kinds`, or `#f`.
(define (paths/find-place pane readings kinds)
  (any (lambda (reading)
         (any (lambda (path)
                (let ([kind (paths/kind-or-open path)])
                  (and (memq kind kinds) (paths/place path kind (cdr reading)))))
              (paths/candidates pane (car reading))))
       readings))

;;; Opens `place` at its 1-based line and column, a line past the end read as the last one.
(define (paths/goto! pane place)
  (let* ([path (paths/place-path place)]
         [numbers (paths/place-numbers place)]
         [line (if (pair? numbers) (car numbers) 1)]
         [col (if (= (length numbers) 2) (cadr numbers) 1)])
    (when (memv 0 numbers)
      (error "paths: line and column numbers start at 1"))
    (let ([buffer (paths/open-file! path)])
      (when buffer
        (goto-location! pane (hash 'target path
                                   'line (- (min line (buffer-line-count buffer)) 1)
                                   'grapheme-col (- col 1)))))
    #t))

;; ── Recognising ───────────────────────────────────────────────────────────────

;;; The URL or path around the char offset `at`, paired with the offset it ends at, or `#f`.
(define (paths/run-at pane at)
  (let* ([line (char-offset->line pane at)]
         [line-start (line->char-offset pane line)]
         [text (car (buffer-lines pane #:range (hash 'start-line line 'end-line (+ line 1))))]
         [col (- at line-start)]
         [span (or (call! "stdlib/url-at" text col)
                   (call! "stdlib/match-at" text col paths/place-pattern))])
    (and span
         (cons (substring text (car span) (cdr span)) (+ line-start (cdr span))))))

;; ── Following ─────────────────────────────────────────────────────────────────

;;; The selected text without the blanks around it, paired with the offset it starts at, or `#f`
;;; for a bare cursor, blanks or several lines.
(define (paths/selected pane selection)
  (and (not (= (selection-anchor selection) (selection-head selection)))
       (let* ([start (selection-start-char selection)]
              [text (buffer-text pane #:range (hash 'start-char start
                                                    'end-char (selection-end-char selection)))]
              [blanks (- (string-length text) (string-length (string-trim text)))]
              [text (string-trim-both text)])
         (and (not (equal? text ""))
              (not (string-contains text "\n"))
              (cons text (+ start blanks))))))

;;; What following `text` does: a procedure that follows it, a string saying why it can't be, or
;;; `#f` when it is no link. See README.md's "Following".
(define (paths/text-target pane text)
  (if (call! "stdlib/url?" text)
      (lambda () (call! "stdlib/open-externally!" text) #t)
      (let* ([readings (paths/readings text)]
             [slash? (string-contains text "/")]
             [place (paths/find-place pane readings (if slash? '(file folder) '(file)))])
        (cond
          [(and place (eq? (paths/place-kind place) 'folder))
           (paths/folder-error (paths/place-path place))]
          [place (lambda () (paths/goto! pane place))]
          [(and (pair? readings) slash? (not (string-contains text "//")))
           (paths/missing-error (car (last readings)))]
          [else #f]))))

(define (paths/target pane)
  (let* ([selection (call! "stdlib/primary-selection" (pane-selections pane))]
         [selected (paths/selected pane selection)]
         [around (and selected (paths/run-at pane (cdr selected)))])
    (if (and around (<= (+ (cdr selected) (string-length (car selected))) (cdr around)))
        (paths/text-target pane (car around))
        (let ([target (and selected (paths/text-target pane (car selected)))])
          (if (procedure? target)
              target
              (let ([around (paths/run-at pane (selection-head selection))])
                (and around (paths/text-target pane (car around)))))))))

;;; Follows the text under the cursor, or returns `#f` when it can't be followed.
(define (paths/follow-text! pane)
  (let ([target (paths/target pane)])
    (and (procedure? target) (target))))

;;; See README.md's "Following".
(define (paths/follow! pane)
  (let ([syntax (paths/syntax pane)])
    (or (and syntax ((cdr syntax) pane))
        (let ([target (paths/target pane)])
          (cond
            [(procedure? target) (target)]
            [(string? target) (error target)]
            [else (log! 'info "paths: no link or path under the cursor") #f])))))
