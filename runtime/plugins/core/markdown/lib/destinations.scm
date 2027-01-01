;;; core:markdown — destinations.scm. See docs/links.md.

;;; The folder of `pane`'s file, or `#f`.
(define (md-destinations/folder pane)
  (let ([file (buffer-path pane)])
    (and file (path-parent file))))

;;; The folder a path that starts with `/` is read from. See docs/links.md's "Destinations".
(define (md-destinations/root pane)
  (or (repository-root (or (md-destinations/folder pane) (cwd)))
      (cwd)))

;;; The `path` that starts with `/`, read from `root`.
(define (md-destinations/under root path)
  (path-join root (string-drop path 1)))

;;; See docs/links.md's "Destinations".
(define (md-destinations/resolve pane path)
  (cond
    [(call! "stdlib/network-path?" path) #f]
    [(string-prefix? "/" path) (md-destinations/under (md-destinations/root pane) path)]
    [else (call! "stdlib/resolve-path" path (md-destinations/folder pane))]))

;;; The absolute `path`, which exists, as a path from `root`, or `#f` outside it. `path->display`
;;; shows a path outside `#:relative` as it does with none.
(define (md-destinations/from-root root path)
  (let ([below (path->display path #:relative root)])
    (and (not (equal? below (path->display path)))
         (string-append "/" (if (equal? (path-separator) "\\")
                                (string-map (lambda (c) (if (char=? c #\\) #\/ c)) below)
                                below)))))

;;; The path a link to the pasted `path` is written with, or `#f` when none would open. See
;;; docs/links.md's "Link paste".
(define (md-destinations/linked pane path)
  (cond
    [(call! "stdlib/network-path?" path) #f]
    [(path-absolute? path)
     (let ([root (md-destinations/root pane)])
       (or (and (call! "stdlib/path-kind" path)
                (md-destinations/from-root root path))
           (and (string-prefix? "/" path)
                (call! "stdlib/path-kind" (md-destinations/under root path))
                path)))]
    [else
     (let ([named (md-destinations/resolve pane path)])
       (and named (call! "stdlib/path-kind" named) path))]))

(define md-destinations/plain (regex "^[^\\s()]*$"))

;;; See docs/links.md's "Destinations".
(define (md-destinations/bare-depth text)
  (cond
    [(string-prefix? "<" text) #f]
    [(pair? (string-matches text md-destinations/plain)) 0]
    [else
     (let ([end (string-length text)])
       (let loop ([i 0] [depth 0])
         (if (= i end)
             depth
             (let ([c (string-ref text i)])
               (cond [(char-whitespace? c) #f]
                     [(char=? c #\() (loop (+ i 1) (+ depth 1))]
                     [(char=? c #\)) (and (> depth 0) (loop (+ i 1) (- depth 1)))]
                     [else (loop (+ i 1) depth)])))))]))

(define (md-destinations/bare? text)
  (and (not (equal? text ""))
       (equal? (md-destinations/bare-depth text) 0)))

(define (md-destinations/angle-safe? text)
  (not (or (string-contains text "<")
           (string-contains text ">")
           (string-contains text "\n"))))

(define (md-destinations/encode text)
  (cond [(md-destinations/bare? text) text]
        [(md-destinations/angle-safe? text) (string-append "<" text ">")]
        [else #f]))

(define (md-destinations/hex-digit byte)
  (cond [(<= 48 byte 57) (- byte 48)]
        [(<= 65 byte 70) (- byte 55)]
        [(<= 97 byte 102) (- byte 87)]
        [else #f]))

;;; See docs/links.md's "Following links".
(define (md-destinations/decode text)
  (if (string-contains text "%")
      (let loop ([bytes (let ([encoded (string->utf8 text)])
                          (map (lambda (i) (bytevector-u8-ref encoded i))
                               (iota (bytevector-length encoded))))]
                 [out '()])
        (cond
          [(null? bytes)
           (guard (_ (#t (error (string-append "markdown: " text " is not valid percent-encoded UTF-8"))))
             (utf8->string (apply bytevector (reverse out))))]
          [(and (= (car bytes) 37) (pair? (cdr bytes)) (pair? (cddr bytes))
                (let ([high (md-destinations/hex-digit (cadr bytes))]
                      [low (md-destinations/hex-digit (caddr bytes))])
                  (and high low (+ (* 16 high) low))))
           => (lambda (byte) (loop (cdddr bytes) (cons byte out)))]
          [else (loop (cdr bytes) (cons (car bytes) out))]))
      text))
