import { useId } from 'react'

type Props = {
  size?: number
  className?: string
}

export function LemonIcon({ size = 20, className }: Props) {
  const uid = useId()
  const bgId = `${uid}-bg`
  const lemonId = `${uid}-lemon`
  const shadowId = `${uid}-shadow`

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 0 512 512"
      width={size}
      height={size}
      className={className}
      aria-hidden="true"
    >
      <defs>
        <linearGradient id={bgId} x1="15%" y1="0%" x2="85%" y2="100%">
          <stop offset="0%" stopColor="#2C2E33" />
          <stop offset="100%" stopColor="#151619" />
        </linearGradient>
        <linearGradient id={lemonId} x1="15%" y1="10%" x2="85%" y2="90%">
          <stop offset="0%" stopColor="#FFE135" />
          <stop offset="55%" stopColor="#F2C212" />
          <stop offset="100%" stopColor="#DC9D06" />
        </linearGradient>
        <filter id={shadowId} x="-25%" y="-25%" width="150%" height="155%">
          <feDropShadow dx="0" dy="14" stdDeviation="14" floodColor="#000000" floodOpacity="0.52" />
        </filter>
      </defs>

      <rect x="0" y="0" width="512" height="512" rx="116" ry="116" fill={`url(#${bgId})`} />
      <rect
        x="3"
        y="3"
        width="506"
        height="506"
        rx="113"
        ry="113"
        fill="none"
        stroke="#FFFFFF"
        strokeOpacity="0.12"
        strokeWidth="6"
      />

      <g filter={`url(#${shadowId})`}>
        <g transform="translate(256 256) rotate(-38)">
          <path
            fill={`url(#${lemonId})`}
            d="M 0,-108
               C 66,-108 112,-82 134,-39
               C 144,-20 160,-17 168,-10
               C 174,-5 174,5 168,10
               C 160,17 144,20 134,39
               C 112,82 66,108 0,108
               C -66,108 -112,82 -134,39
               C -144,20 -160,17 -168,10
               C -174,5 -174,-5 -168,-10
               C -160,-17 -144,-20 -134,-39
               C -112,-82 -66,-108 0,-108 Z"
          />
          <path
            fill="none"
            stroke="#FFFCE6"
            strokeOpacity="0.95"
            strokeWidth="16"
            strokeLinecap="round"
            d="M -56,-46 C -22,-68 18,-68 50,-50"
          />
        </g>
      </g>
    </svg>
  )
}
